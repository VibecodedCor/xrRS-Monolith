//! Things that lie about until they are destroyed and leave their parts: `CDestroyablePhysicsObject`
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::loose::{self, Loose};
use super::pieces::{self, Pieces};
use super::receiver::Receiver;
use super::{of_model, world, NO_BONE};
use crate::solids::skeleton::Skeleton;
use crate::condition::read_immunities;
use crate::graphics::hands as models;
use crate::handles::Sound;
use crate::hit::{kind, Blow, Sizes};
use crate::math::random::{random_dir, Shared};
use crate::math::scalar::similar;
use crate::math::{Matrix, Vec3, EPS_L};
use crate::weather_config::Section;
use crate::world_things::weaken;
use crate::whole::{everybody, Deed, Me, What, Whole};
use std::ffi::CString;

/// `CDestroyablePhysicsObject`. It starts with a [`Loose`], as C++ calls both for what scripts do with them.
#[repr(C)]
pub struct Destroyable {
    pub(super) loose: Loose,
    /// What is left of it once it is destroyed
    pieces: Pieces,
    health: f32,
    immunities: Sizes,
    /// How much a hit does that is on no bone
    usual_hit: f32,
    receiver: Receiver,
    /// When it is destroyed
    sound: Option<Sound>,
    dust: Option<CString>,
}

/// How much hits on each bone do
unsafe fn read_damages(d: *mut Destroyable) {
    const NAME: &core::ffi::CStr = c"damage_section";
    let me = (*d).loose.me;
    let model = me.model();
    let lines = super::lines(of_model(me.solid), NAME);
    (*d).usual_hit = weaken(Some(model), lines, NAME).hit;
}

unsafe fn appear(d: *mut Destroyable, deed: Deed) -> bool {
    let me = (*d).loose.me;
    if !Loose::does(&raw mut (*d).loose, deed) {
        return false;
    }
    let ini = models::settings(me.model());
    let has = |section| !ini.is_null() && me.has_section(ini, section);
    let pieces = &raw mut (*d).pieces;
    ((*pieces).waits, (*pieces).leaves_skeletons) = (0, true);
    if has(c"destroyed") {
        pieces::load(pieces, ini, c"destroyed", true);
    }
    read_damages(d);
    if !ini.is_null() {
        let config = me.config_at(ini);
        if has(c"immunities") {
            read_immunities(&Section::new(&config, c"immunities"), false, &mut (*d).immunities);
        }
        (*d).receiver.listen(me.solid);
        if has(c"sound") {
            let name = Section::new(&config, c"sound").ask_text(c"break_sound", true);
            (*d).sound = Some(Sound::new(name.unwrap_or_default()));
        }
        if has(c"particles") {
            (*d).dust = Section::new(&config, c"particles").ask_name(c"destroy_particles", true).map(CString::from);
        }
    }
    me.load_effects();
    loose::start_animation(&raw mut (*d).loose, me.record(deed));
    true
}

unsafe fn hit(d: *mut Destroyable, deed: Deed) {
    let me = (*d).loose.me;
    me.tell_hit(deed);
    let blow = *deed.blow();
    let on_bone = if blow.bone == NO_BONE { (*d).usual_hit } else { models::param(me.model(), blow.bone, 0) };
    let power = blow.power * (*d).immunities[blow.kind as usize] * on_bone;
    me.usual(deed);
    (*d).health -= power;
    if (*d).health > 0.0 {
        return;
    }
    let pieces = &raw mut (*d).pieces;
    pieces::be_hit(pieces, &blow);
    if (*pieces).can_be_destroyed() {
        destroy(d, pieces, &blow);
    }
}

unsafe fn destroy(d: *mut Destroyable, pieces: *mut Pieces, blow: &Blow) {
    let me = (*d).loose.me;
    me.object.show(false);
    me.tell_death(blow.who);
    pieces::destroy(pieces, me.solid, me.object.id(), c"physic_destroyable_object");
    if let Some(sound) = (*d).sound.as_ref().filter(|sound| sound.exists()) {
        sound.play_from(me.object.address(), &me.object.position(), 0);
    }
    if let Some(name) = &(*d).dust {
        me.start_effects(name, &dust_of(blow.dir, everybody().random()));
    }
    super::think(me.solid, true);
}

/// How the dust stands, upright and turned to the hit. None if the hit comes from right above or
/// below.
fn dust(hit: Vec3) -> Option<Matrix> {
    let up = Vec3::new(0.0, 1.0, 0.0);
    if similar(up.dot(hit).abs(), 1.0, EPS_L) {
        return None;
    }
    let i = up.cross(hit).normalize();
    Some(Matrix::from_axes(i, up, i.cross(up), Vec3::ZERO))
}

fn dust_of(hit: Vec3, random: &Shared) -> Matrix {
    let mut place = dust(hit);
    while place.is_none() {
        place = dust(random_dir(random)); // any other will do
    }
    place.unwrap_or(Matrix::IDENTITY)
}

impl Whole for Destroyable {
    const IS: u32 = Loose::IS;
    const WANTS: u32 = Loose::WANTS | What::LookChanged.bit();

    unsafe fn new(me: Me) -> Destroyable {
        Destroyable { loose: Loose::new(me), pieces: Pieces::default(), health: 1.0, immunities: [1.0; kind::COUNT], usual_hit: 1.0, receiver: Receiver::default(), sound: None, dust: None }
    }

    unsafe fn does(d: *mut Destroyable, deed: Deed) -> bool {
        let loose = &raw mut (*d).loose;
        let me = (*loose).me;
        match deed.what {
            What::Comes => return appear(d, deed),
            What::Hit => hit(d, deed),
            What::Bumped => (*d).receiver.struck(me.solid, deed.which as u16, world::struck(deed)),
            What::Think => {
                Loose::does(loose, deed);
                pieces::think(&raw mut (*d).pieces, me.solid);
            }
            What::LookChanged => {
                super::drop_shell(me.solid);
                me.usual(deed);
            }
            What::Goes => {
                Loose::does(loose, deed);
                pieces::forget(&raw mut (*d).pieces);
                (*d).receiver.forget();
            }
            _ => return Loose::does(loose, deed),
        }
        true
    }

    unsafe fn skeleton(it: *mut Destroyable) -> Option<*mut Skeleton> {
        Some(&raw mut (*it).loose.skeleton)
    }

    unsafe fn pieces(it: *mut Destroyable) -> Option<*mut Pieces> {
        Some(&raw mut (*it).pieces)
    }
}

impl Destroyable {
    /// `CanRemoveObject`: nothing of it is seen or heard any more.
    pub(super) unsafe fn can_vanish(d: *const Destroyable) -> bool {
        !(*d).loose.me.has_effects() && !(*d).sound.as_ref().is_some_and(Sound::plays)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dust_stands_upright() {
        assert!(dust(Vec3::new(0.0, -1.0, 0.0)).is_none());
        let m = dust(Vec3::new(0.0, 0.0, 1.0)).unwrap();
        assert_eq!((m.i, m.k), (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)));
    }
}
