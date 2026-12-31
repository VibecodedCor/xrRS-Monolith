//! The effects that play on the bones of a body or a thing: which bones can have some, which play there, for how long
//! and for whom. `CParticlesPlayer` of `src/xrGame`.

use super::effects::{age, along, angles, nearest, on_bone};
use super::shown::{now, Ref};
use super::NONE;
use crate::configs::Config;
use crate::graphics::hands::{self as models, Bones};
use crate::math::random::Shared;
use crate::math::{Matrix, Vec3};
use crate::num::scan_floats;
use crate::object::Object;
use core::ffi::{c_char, c_void, CStr};

struct Effect {
    shown: Ref,
    /// Heading, pitch and bank
    turned: Vec3,
    /// The object it was started for
    sender: u16,
    /// Milliseconds, or [`FOREVER`]
    left: u32,
}

struct Bone {
    index: u16,
    offset: Vec3,
    effects: Vec<Effect>,
}

/// Which effects are meant
#[derive(Clone, Copy)]
enum Which<'a> {
    Of(u16),
    Named(&'a CStr),
}

impl Which<'_> {
    fn means(self, effect: &Effect) -> bool {
        match self {
            Which::Of(sender) => effect.sender == sender,
            Which::Named(name) => effect.shown.is_named(name),
        }
    }
}

/// `XrRsBoneEffects`. The object uses it on one thread.
pub struct Player {
    /// Whose bones they are. None before it is in the world, and after
    object: Option<Object>,
    bones: Vec<Bone>,
    /// A bit for each bone that can have effects
    used: u64,
    /// Did anything play at the last update?
    active: bool,
    /// How fast the object moves
    speed: Vec3,
}

fn bit(bone: u16) -> u64 {
    1u64.wrapping_shl(bone as u32)
}

fn by(turned: Vec3) -> Matrix {
    Matrix::from_hpb(turned.x, turned.y, turned.z)
}

unsafe fn model_of(object: Object) -> Bones {
    models::bones(object.visual().cast())
}

/// Where a place on a bone of an object is in the world
unsafe fn place_on(object: Object, bone: u16, offset: Vec3) -> Vec3 {
    on_bone(&object.place(), &*models::bone(model_of(object), bone), offset)
}

impl Player {
    /// Until [`Player::load`] only the first bone has effects.
    fn new() -> Player {
        let mut player = Player { object: None, bones: Vec::new(), used: 0, active: false, speed: Vec3::ZERO };
        player.add_bone(0, Vec3::ZERO);
        player
    }

    fn add_bone(&mut self, index: u16, offset: Vec3) {
        self.bones.push(Bone { index, offset, effects: Vec::new() });
        self.used |= bit(index);
    }

    /// The bones that can have effects, and where on them, are in the file of the model. Effects that play already go on alone.
    unsafe fn load(&mut self, model: Bones, config: Option<&Config>) {
        self.bones.clear();
        self.used = 0;
        for line in config.and_then(|c| c.section(b"particle_bones")).map_or(&[][..], |s| s.lines()) {
            let index = models::find(model, line.first.c_text());
            if index != NONE {
                let mut offset = [0.0; 3];
                scan_floats(line.second.text(), &mut offset);
                self.add_bone(index, Vec3::from(offset));
            }
        }
        if self.bones.is_empty() {
            self.add_bone(models::root(model), Vec3::ZERO);
            // As it always was: the first bone, whichever the root is.
            self.used = 1;
        }
    }

    /// The bones that are meant by one, or by [`NONE`] for all
    fn on(&mut self, bone: u16) -> impl Iterator<Item = &mut Bone> {
        let mut one = bone != NONE;
        self.bones.iter_mut().filter(move |b| bone == NONE || b.index == bone && core::mem::take(&mut one))
    }

    /// The first bone with effects from a bone up to the root
    unsafe fn nearest(&self, model: Bones, bone: u16) -> u16 {
        let mut up = [0; 64]; // a skeleton has no more
        let mut count = 0;
        let mut at = bone;
        while at != NONE && count < up.len() {
            up[count] = at;
            count += 1;
            at = models::parent(model, at);
        }
        nearest(self.used, &up[..count])
    }

    /// Starts an effect on a bone, or on all, or changes the one of that name that is there already.
    unsafe fn start(&mut self, name: &CStr, bone: u16, turned: &Matrix, sender: u16, left: u32) {
        let object = self.object.expect("effects on nothing");
        let is_exact = bone == NONE;
        let kept = angles(turned);
        let mut any = is_exact; // nothing to follow yet, but the next update looks
        for bone in self.on(bone) {
            let at = match bone.effects.iter().position(|e| e.shown.is_named(name)) {
                Some(i) => {
                    let effect = &mut bone.effects[i];
                    (effect.turned, effect.sender, effect.left) = (kept, sender, left);
                    i
                }
                None => {
                    bone.effects.push(Effect { shown: Ref::new(name, false, true), turned: kept, sender, left });
                    bone.effects.len() - 1
                }
            };
            let mut place = if is_exact { *turned } else { by(kept) };
            place.c = place_on(object, bone.index, bone.offset);
            let shown = &bone.effects[at].shown;
            shown.follow(&place, &Vec3::ZERO);
            if !shown.plays() {
                shown.play(false);
            }
            any = true;
        }
        self.active |= any;
    }

    /// Lets effects run out, or ends them at once.
    unsafe fn stop(&mut self, bone: u16, which: Which, at_once: bool) {
        for bone in self.on(bone) {
            let mut one = matches!(which, Which::Named(_)); // only the first of a name
            let mut may = true;
            bone.effects.retain(|effect| {
                if !may || !which.means(effect) {
                    return true;
                }
                may = !core::mem::take(&mut one);
                if at_once {
                    effect.shown.end();
                } else {
                    effect.shown.stop(true);
                }
                !at_once
            });
        }
        self.update();
    }

    /// All effects follow their bones. Those that are over go.
    unsafe fn update(&mut self) {
        if !core::mem::take(&mut self.active) {
            return;
        }
        let Some(object) = self.object else { return };
        let (delta, speed) = (now().1, self.speed);
        let mut active = false;
        for bone in &mut self.bones {
            bone.effects.retain_mut(|effect| {
                let mut place = by(effect.turned);
                place.c = place_on(object, bone.index, bone.offset);
                effect.shown.follow(&place, &speed);
                let (left, stops) = age(effect.left, delta);
                effect.left = left;
                if stops {
                    effect.shown.stop(true);
                }
                let plays = effect.shown.plays();
                if !plays {
                    effect.shown.end();
                }
                active |= plays;
                plays
            });
        }
        self.active = active;
    }

    fn end_all(&mut self) {
        for effect in self.bones.iter_mut().flat_map(|b| b.effects.drain(..)) {
            effect.shown.end();
        }
    }
}

// ---- the effects of an object, for Rust. Nothing happens to one that has none. ----

impl Player {
    /// `CParticlesPlayer` of an object
    pub(crate) unsafe fn of<'a>(object: Object) -> Option<&'a mut Player> {
        object.is(crate::object::Kind::PhysicsShellHolder).then(|| object.effects())
    }
}

/// `StartParticles`: upright, on a bone or on all that can have effects ([`NONE`]). `left`: milliseconds, or [`FOREVER`]
pub(crate) unsafe fn show(object: Object, name: &CStr, bone: u16, sender: u16, left: u32) {
    if let Some(player) = Player::of(object) {
        xr_rs_bone_effects_start_along(player, name.as_ptr(), bone, &Vec3::new(0.0, 1.0, 0.0), sender, left);
    }
}

/// On all bones with effects
pub(crate) const ALL: u16 = NONE;
/// Until somebody stops them
pub(crate) const FOREVER: u32 = u32::MAX;

/// `StopParticles`: all with this name, at once
pub(crate) unsafe fn hide(object: Object, name: &CStr) {
    if let Some(player) = Player::of(object) {
        player.stop(NONE, Which::Named(name), true);
    }
}

/// `StartParticles`: on all bones with effects, turned like this, until somebody stops them
pub(crate) unsafe fn show_turned(object: Object, name: &CStr, turned: &Matrix) {
    if let Some(player) = Player::of(object) {
        xr_rs_bone_effects_start(player, name.as_ptr(), NONE, turned, object.id(), FOREVER);
    }
}

/// `StopParticles`: those that `sender` started on this bone, or on all with [`NONE`], at once
pub(crate) unsafe fn hide_of(object: Object, sender: u16, bone: u16) {
    if let Some(player) = Player::of(object) {
        player.stop(bone, Which::Of(sender), true);
    }
}

/// The same, but they end as they are made to.
pub(crate) unsafe fn let_end(object: Object, sender: u16, bone: u16) {
    if let Some(player) = Player::of(object) {
        player.stop(bone, Which::Of(sender), false);
    }
}

/// `LoadParticles`: which bones of its model can have effects
pub(crate) unsafe fn load(object: Object, model: Bones) {
    if let Some(player) = Player::of(object) {
        player.load(model, crate::whole::own_lines(models::settings(model)));
    }
}

/// `IsPlaying`
pub(crate) unsafe fn play(object: Object) -> bool {
    Player::of(object).is_some_and(|player| xr_rs_bone_effects_play(player))
}

/// `GetRandomBone`: one of the bones with effects
pub(crate) unsafe fn some_bone(object: Object) -> Option<u16> {
    Player::of(object).map(|player| xr_rs_bone_effects_any(player, crate::whole::everybody().random())).filter(|&bone| bone != NONE)
}

/// `SetParentVel`
pub(crate) unsafe fn drift(object: Object, speed: Vec3) {
    if let Some(player) = Player::of(object) {
        player.speed = speed;
    }
}

pub fn xr_rs_bone_effects_new() -> *mut Player {
    Box::into_raw(Box::new(Player::new()))
}

/// # Safety
/// `player` must be from [`xr_rs_bone_effects_new`] and not be used any more. The other functions need one that still is.
pub unsafe fn xr_rs_bone_effects_delete(player: *mut Player) {
    drop(Box::from_raw(player));
}

/// `config`: what came with the model, or null
///
/// # Safety
/// The model is there.
pub unsafe fn xr_rs_bone_effects_load(player: &mut Player, model: Bones, config: *const Config) {
    player.load(model, config.as_ref());
}

/// It gets into the world, or out of it with null.
///
/// # Safety
/// The object stays there until then.
pub unsafe fn xr_rs_bone_effects_on(player: &mut Player, object: *mut c_void) {
    if object.is_null() {
        player.end_all();
    }
    player.object = Object::new(object);
}

pub fn xr_rs_bone_effects_speed(player: &mut Player, speed: &Vec3) {
    player.speed = *speed;
}

/// One of the bones with effects by chance
pub fn xr_rs_bone_effects_any(player: &Player, random: &Shared) -> u16 {
    match player.bones.len() {
        0 => NONE,
        count => player.bones[random.draw(|r| r.rand_i_max(count as i32)) as usize].index,
    }
}

/// The first bone with effects from a bone up to the root
///
/// # Safety
/// The model is that of the player.
pub unsafe fn xr_rs_bone_effects_nearest(player: &Player, model: Bones, bone: u16) -> u16 {
    player.nearest(model, bone)
}

/// `bone`: the first one from there up to the root that can have effects, or [`NONE`] for all. `left`: milliseconds, or [`FOREVER`].
///
/// # Safety
/// `name` ends with a zero.
pub unsafe fn xr_rs_bone_effects_start(player: &mut Player, name: *const c_char, bone: u16, turned: &Matrix, sender: u16, left: u32) {
    let mut on = bone;
    if bone != NONE {
        let object = player.object.expect("effects on nothing");
        on = player.nearest(model_of(object), bone);
        if on == NONE {
            return;
        }
    }
    player.start(CStr::from_ptr(name), on, turned, sender, left);
}

/// The same for an effect that looks along `dir`
///
/// # Safety
/// `name` ends with a zero.
pub unsafe fn xr_rs_bone_effects_start_along(player: &mut Player, name: *const c_char, bone: u16, dir: &Vec3, sender: u16, left: u32) {
    xr_rs_bone_effects_start(player, name, bone, &along(*dir), sender, left);
}

/// Those with this name, or without one those of `sender`. `bone`: [`NONE`] for all
///
/// # Safety
/// `name` ends with a zero or is null.
pub unsafe fn xr_rs_bone_effects_stop(player: &mut Player, name: *const c_char, sender: u16, bone: u16, at_once: bool) {
    let which = if name.is_null() { Which::Of(sender) } else { Which::Named(CStr::from_ptr(name)) };
    player.stop(bone, which, at_once);
}

/// `AutoStopParticles`
///
/// # Safety
/// `name` ends with a zero.
pub unsafe fn xr_rs_bone_effects_set_time(player: &mut Player, name: *const c_char, bone: u16, left: u32) {
    let name = CStr::from_ptr(name);
    for bone in player.on(bone) {
        if let Some(effect) = bone.effects.iter_mut().find(|e| e.shown.is_named(name)) {
            effect.left = left;
        }
    }
}

/// Once in every frame
///
/// # Safety
/// The object is there with its model.
pub unsafe fn xr_rs_bone_effects_update(player: &mut Player) {
    player.update();
}

/// Some play, or have just been started.
pub fn xr_rs_bone_effects_play(player: &Player) -> bool {
    player.active
}

/// `MakeXFORM`: a place on a bone of an object in the world, turned so that it looks along `dir`
///
/// # Safety
/// The object is there with its model.
pub unsafe fn xr_rs_effect_on_bone(object: *mut c_void, bone: u16, dir: &Vec3, offset: &Vec3, to: &mut Matrix) {
    *to = along(*dir);
    to.c = place_on(Object::new(object).expect("effects on nothing"), bone, *offset);
}
