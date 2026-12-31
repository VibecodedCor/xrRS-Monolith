//! Panes and boxes that stand still until they break: `CBreakableObject`

use crate::graphics::hands as models;
use super::{parts, some, Shell, Solid, NO_BONE};
use crate::entities::fields::ALifeObjectBreakableFields;
use crate::hit::Blow;
use crate::math::random::Shared;
use crate::math::{Vec3, EPS};
use crate::num;
use crate::object::Object;
use crate::physics::{hands, made};
use crate::weather_config::Section;
use crate::whole::{self, everybody, is, Deed, Me, What, Whole};
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// `ALife::EHitType`
mod kind {
    pub const STRIKE: u32 = 7;
    pub const EXPLOSION: u32 = 8;
}

/// From the last section that was read
struct Settings {
    /// Milliseconds until the splinters are gone
    stays: AtomicU32,
    /// How hard a collision must be, and a hit. Floats
    least_collision: AtomicU32,
    least_hit: AtomicU32,
    immunity: AtomicU32,
}

static SETTINGS: Settings = Settings {
    stays: AtomicU32::new(0),
    least_collision: AtomicU32::new(5f32.to_bits()),
    least_hit: AtomicU32::new(0),
    immunity: AtomicU32::new(0.1f32.to_bits()),
};

fn float(setting: &AtomicU32) -> f32 {
    f32::from_bits(setting.load(Relaxed))
}

/// `CBreakableObject`
pub struct Pane {
    me: Me,
    health: f32,
    broke_at: u32,
    /// Its shape as long as it is whole, then the shell of its splinters
    whole: *mut c_void,
    splinters: Shell,
    /// The hardest collision of this step: how hard, where and which way
    damage: f32,
    point: Vec3,
    dir: Vec3,
    is_struck: bool,
    is_gone: bool,
}

fn fresh(me: Me) -> Pane {
    Pane {
        me,
        health: 1.0,
        broke_at: 0,
        whole: null_mut(),
        splinters: null_mut(),
        damage: 0.0,
        point: Vec3::ZERO,
        dir: Vec3::ZERO,
        is_struck: false,
        is_gone: false,
    }
}

/// `CheckHitBreak`: true if it breaks. What it runs into always breaks it.
fn breaks(health: &mut f32, power: f32, strike: bool, immunity: f32, least: f32) -> bool {
    if !strike && power > least {
        *health -= power * immunity;
    }
    *health <= 0.0 || strike
}

unsafe fn hit(b: *mut Pane, s: *mut Solid, hit: &Blow) {
    if breaks(&mut (*b).health, hit.power, hit.kind == kind::STRIKE, float(&SETTINGS.immunity), float(&SETTINGS.least_hit)) && (*s).shell.is_null() {
        break_up(b, s);
    }
    let Some(shell) = some((*s).shell) else { return };
    if hit.kind == kind::EXPLOSION {
        // Each part flies with its largest side ahead.
        let each = hit.impulse / f32::from(hands::part_count(shell));
        for part in parts(shell) {
            let mut side = Vec3::ZERO;
            hands::largest_side(part, &mut side);
            let side = side.mul(if side.dot(hit.dir) > 0.0 { 1.0 } else { -1.0 });
            hands::hit_part_in(part, &Vec3::ZERO, &side, each);
        }
    } else if hit.impulse > EPS && hit.bone != NO_BONE {
        hands::hit_bone(shell, &{ hit.place.0 }, &hit.dir, hit.impulse, hit.bone);
    }
}

/// `Break`, `CreateBroken`, `ActivateBroken`
unsafe fn break_up(b: *mut Pane, s: *mut Solid) {
    drop_whole(b);
    let (object, model) = (Object::of_solid(s), super::bones(s));
    object.work(true);
    let shell = made::splinters(object);
    (*b).splinters = shell;
    hands::set_mass(shell, hands::shell_mass(shell) * 0.1 * 100.0);
    made::add_box_mass(shell, hands::shell_mass(shell) / 100.0);
    hands::smooth(shell, 0.3);
    let range = *models::range(models::look(model));
    let half = range.max.sub(range.min).mul(0.5);
    let larger = |a: f32, b: f32| if a > b { a } else { b };
    made::limit_bounds(shell, larger(larger(half.x, half.y), half.z) * 2.0);

    (*s).shell = shell;
    made::start(shell, object);
    models::calculate_anew(model);
    super::follow(s, shell, hands::place);
    for part in parts(shell) {
        let point = near(everybody().random());
        let dir = near(everybody().random()).normalize();
        hands::hit_part_in(part, &point, &dir, everybody().random().rand_f_range(0.5, 3.0));
    }
    (*b).broke_at = super::now();
    super::think(s, true);
}

/// The compiler takes the numbers for the last axis first.
fn near(random: &Shared) -> Vec3 {
    let one = || random.rand_f_range(-0.3, 0.3);
    let (z, y, x) = (one(), one(), one());
    Vec3::new(x, y, z)
}

unsafe fn drop_whole(b: *mut Pane) {
    made::free_whole(core::mem::replace(&mut (*b).whole, null_mut()));
}

/// `net_Destroy`, before the classes above do theirs
unsafe fn leave(b: *mut Pane, s: *mut Solid) {
    drop_whole(b);
    if let Some(shell) = some((*b).splinters) {
        made::free(shell);
        super::think(s, false);
    }
    (*s).shell = null_mut();
    *b = fresh((*b).me);
}

/// `shedule_Update`: the splinters are gone after a while.
unsafe fn think(b: *mut Pane, s: *mut Solid) {
    if !(*s).shell.is_null() && !(*b).is_gone && super::now().wrapping_sub((*b).broke_at) > SETTINGS.stays.load(Relaxed) {
        super::vanish(s);
        (*b).is_gone = true;
    }
}

fn read(section: &Section) {
    SETTINGS.stays.store((num::atoi(section.text(c"remove_time")) as u32).wrapping_mul(1000), Relaxed);
    SETTINGS.least_hit.store(section.float(c"hit_break_threthhold").to_bits(), Relaxed);
    SETTINGS.least_collision.store(section.float(c"collision_break_threthhold").to_bits(), Relaxed);
    SETTINGS.immunity.store(section.float(c"immunity_factor").to_bits(), Relaxed);
}

impl Pane {
    /// `CollisionHit`: something runs into it. Only the hardest one counts, once the step of the physics is over.
    fn struck(&mut self, damage: f32, dir: Vec3, point: Vec3) {
        if float(&SETTINGS.least_collision) < damage && self.damage < damage {
            (self.is_struck, self.damage, self.point, self.dir) = (true, damage, point, dir);
        }
    }
}

impl Whole for Pane {
    const IS: u32 = is::WITHOUT_CELLS | is::WITHOUT_SHADOW;
    const WANTS: u32 = What::Reads.bit();

    unsafe fn new(me: Me) -> Pane {
        fresh(me)
    }

    unsafe fn does(b: *mut Pane, deed: Deed) -> bool {
        let me = (*b).me;
        let s = me.solid;
        match deed.what {
            What::Reads => {
                me.usual(deed);
                read(&Section::new(&whole::config(), deed.text()));
                me.pace(1000);
            }
            What::Comes => {
                let health = me.record(deed).of::<ALifeObjectBreakableFields>().health;
                let is_here = me.usual(deed);
                me.be_hit_by_bones();
                assert!(!me.model().is_null(), "{} has no bones", super::said(me.object.name()));
                (*b).health = health;
                me.work(false);
                me.show(true, true);
                (*b).whole = made::whole(me.object);
                (*b).is_gone = false;
                return is_here;
            }
            What::Think => {
                me.usual(deed);
                think(b, s);
            }
            What::Frame => {
                me.usual(deed);
                if let Some(shell) = some((*s).shell).filter(|&shell| hands::is_full_active(shell)) {
                    super::follow(s, shell, hands::shown);
                }
            }
            What::Bumped => {
                let by = super::world::struck(deed);
                (*b).struck(by.power, *by.dir, *by.at);
            }
            // That step is over.
            What::StepOver if (*b).is_struck => {
                let (dir, point, power) = ((*b).dir, (*b).point, (*b).damage);
                super::strike(s, dir, point, power, models::root(me.model()), me.object.id());
                (*b).damage = 0.0;
                (*b).is_struck = false;
            }
            What::StepOver | What::Export => {}
            What::Hit => hit(b, s, deed.blow()),
            What::Goes => {
                leave(b, s);
                me.usual(deed);
                me.drop_model();
            }
            _ => return me.usual(deed),
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breaks_by_hits_and_by_what_runs_into_it() {
        let mut health = 1.0;
        assert!(!breaks(&mut health, 2.0, false, 0.25, 3.0)); // too weak
        assert_eq!(health, 1.0);
        assert!(!breaks(&mut health, 2.0, false, 0.25, 1.0));
        assert_eq!(health, 0.5);
        assert!(breaks(&mut health, 2.0, false, 0.25, 1.0));
        assert!(breaks(&mut 1.0, 0.0, true, 0.25, 1.0));
    }
}
