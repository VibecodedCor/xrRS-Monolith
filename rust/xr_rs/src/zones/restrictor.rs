//! Zones that only have a shape: `CSpaceRestrictor`, which keeps NPCs in or out, what is built on it for scripts, `CScriptZone` and
//! `CSmartZone`, and the objects of smart covers. An [`Anomaly`](super::Anomaly) has a [`Restrictor`] too.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::area;
use crate::collide_form::Form;
use crate::configs::log;
use crate::engine_device::data;
use crate::entities::for_game;
use crate::entities::fields::{ALifeSpaceRestrictorFields, SmartCoverFields};
use crate::entities::kinds::Kind as Record;
use crate::math::Sphere;
use crate::navigation::here;
use crate::navigation::zones::{Everyone, Zone};
use crate::object::Object;
use crate::rules::ffi::exports;
use crate::scripts::listeners::Event;
use crate::senses::{Touch, Touching};
use crate::stalkers::level_covers;
use crate::whole::{is, Deed, Kind, Me, What, Whole};
use core::ffi::c_void;
use std::sync::Arc;

/// `RestrictionSpace::eRestrictorTypeNone`: it keeps nobody.
pub(crate) const NOBODY: u8 = 3;
/// `STYPE_VISIBLEFORAI` and `STYPE_FEELVISIONIGNORE`
const FOR_AI: u32 = 1 << 3;
const NOT_IN_SIGHT: u32 = 1 << 11;

/// `CSpaceRestrictor`, `XrRsRestrictor` in C++, which reads the first field
#[repr(C)]
pub struct Restrictor {
    /// `m_space_restrictor_type`: 1 keeps everybody in, 2 out, others only those who are told so, and [`NOBODY`]
    pub keeps: u8,
    zone: Arc<Zone>,
    pub(crate) me: Me,
}

impl Restrictor {
    /// It stays where it is, since C++ keeps its address.
    pub unsafe fn new(me: Me) -> Box<Restrictor> {
        Box::new(Restrictor { keeps: NOBODY, zone: Arc::new(Zone::new(look_at(me.object))), me })
    }

    pub fn zone(&self) -> &Zone {
        &self.zone
    }

    /// Is it one that ways have to respect?
    fn counts(&self) -> bool {
        self.keeps != NOBODY && here::has_level()
    }

    /// Those who walk here get to know it.
    pub unsafe fn register(&self) {
        let everyone = match self.keeps {
            1 => Some(Everyone::StaysIn),
            2 => Some(Everyone::KeepsOut),
            _ => None,
        };
        let name = self.me.object.name();
        here::level(|level, _| here::restrictions().lock().add(name.text(), self.zone.clone(), everyone, level, now()));
    }

    pub unsafe fn unregister(&self) {
        here::restrictions().lock().remove(self.me.object.name().text(), now());
    }

    /// What `CSpaceRestrictor` does then
    pub unsafe fn usual(r: *mut Restrictor, deed: Deed) -> bool {
        let me = (*r).me;
        match deed.what {
            What::Comes => {
                (*r).zone.moved();
                let record = me.record(deed);
                assert!(record.is(Record::ALifeSpaceRestrictor), "a zone has the record of something else");
                (*r).keeps = record.of::<ALifeSpaceRestrictorFields>().restrictor_type;
                for_game::take_shape(me.object, deed.with());
                if !me.usual(deed) {
                    return false;
                }
                if (*r).keeps > NOBODY {
                    let name = me.object.name();
                    let name = String::from_utf8_lossy(name.text());
                    log(format!("! Unsupported restrictor type {} on '{name}', using non-default restriction", (*r).keeps).as_bytes());
                    (*r).keeps = 0;
                }
                let is_anomaly = !matches!(me.kind, Kind::Restrictor | Kind::ScriptZone | Kind::SmartZone);
                // NPCs notice what harms them, whatever is set for the damage.
                if !is_anomaly || matches!(me.kind, Kind::Radioactive | Kind::Campfire) {
                    me.object.set_in_tree(FOR_AI, false);
                }
                // One sees through anomalies.
                if is_anomaly {
                    me.object.set_in_tree(NOT_IN_SIGHT, true);
                }
                me.show(false, false);
                if (*r).counts() {
                    (*r).register();
                }
            }
            What::Goes => {
                me.usual(deed);
                if (*r).counts() {
                    (*r).unregister();
                }
            }
            What::Moves => {
                me.usual(deed);
                (*r).zone.moved();
            }
            _ => return me.usual(deed),
        }
        true
    }
}

impl Drop for Restrictor {
    fn drop(&mut self) {
        self.zone.close(); // Restrictions that still have it keep its last place.
    }
}

unsafe fn now() -> u32 {
    (*data()).time.global_ms
}

/// Shows where the zone is now, to whatever thread asks.
fn look_at(zone: Object) -> Box<crate::navigation::zones::Look> {
    let zone = zone.address() as usize;
    Box::new(move |found| {
        let zone = Object::new(zone as *mut c_void).expect("it was one before");
        // SAFETY: it is asked until the zone is closed, and C++ keeps the object until then.
        let Some(form) = (unsafe { Form::of(zone.shape()) }) else { return };
        found(&zone.place(), form.ball_in_world(), form.zone_shapes());
    })
}

/// `CSpaceRestrictor` and `CSmartZone`: nothing but that
pub struct Plain {
    restrictor: Box<Restrictor>,
}

impl Whole for Plain {
    const IS: u32 = is::WITHOUT_CELLS;
    const WANTS: u32 = What::Moves.bit();

    unsafe fn new(me: Me) -> Plain {
        Plain { restrictor: Restrictor::new(me) }
    }

    unsafe fn does(z: *mut Plain, deed: Deed) -> bool {
        Restrictor::usual(&raw mut *(*z).restrictor, deed)
    }
}

/// `CScriptZone`: tells scripts who comes and goes.
#[repr(C)]
pub struct ScriptZone {
    restrictor: Box<Restrictor>,
    inside: Touching,
    me: Me,
}

impl ScriptZone {
    /// Those who are in it
    pub fn inside(&self) -> Vec<Object> {
        self.inside.all().into_iter().filter_map(Object::new).collect()
    }
}

/// What it feels at the moment
struct Feels<'a> {
    me: Me,
    inside: &'a Touching,
    ball: Sphere,
}

impl Touch for Feels<'_> {
    fn gather(&mut self) {
        let near: Vec<_> = area::touching(self.ball.p, self.ball.r).into_iter().map(Object::address).collect();
        self.inside.set_near(&near);
    }
    fn destroyed(&mut self, thing: area::Object) -> bool {
        Object::new(thing).is_some_and(Object::goes)
    }
    fn contact(&mut self, thing: area::Object) -> bool {
        // SAFETY: the zone and what is near are in the level.
        unsafe {
            let (Some(form), Some(thing)) = (Form::of(self.me.object.shape()), Object::new(thing)) else { return false };
            form.is_touched_by(thing)
        }
    }
    fn begin(&mut self, thing: area::Object) {
        // SAFETY: as above
        unsafe { self.me.object.call_back_with_me(Event::ZoneEnter, Object::new(thing)) };
    }
    fn end(&mut self, thing: area::Object) {
        if !self.destroyed(thing) {
            // SAFETY: as above
            unsafe { self.me.object.call_back_with_me(Event::ZoneExit, Object::new(thing)) };
        }
    }
}

impl Whole for ScriptZone {
    const IS: u32 = is::WITHOUT_CELLS;
    const WANTS: u32 = What::Moves.bit() | What::Forgets.bit();

    unsafe fn new(me: Me) -> ScriptZone {
        ScriptZone { restrictor: Restrictor::new(me), inside: Touching::default(), me }
    }

    unsafe fn does(z: *mut ScriptZone, deed: Deed) -> bool {
        let me = (*z).me;
        let inside = &(*z).inside;
        match deed.what {
            What::Comes => inside.clear(),
            What::Think => {
                me.usual(deed);
                let Some(form) = Form::of(me.object.shape()) else { return true };
                inside.update(&mut Feels { me, inside, ball: form.ball_in_world() }, now());
                return true;
            }
            What::Forgets => {
                let thing = deed.with();
                if inside.all().contains(&thing) {
                    me.object.call_back_with_me(Event::ZoneExit, Object::new(thing));
                }
                inside.forget(&mut Feels { me, inside, ball: Sphere::default() }, thing);
                return true;
            }
            _ => {}
        }
        Restrictor::usual(&raw mut *(*z).restrictor, deed)
    }
}

/// `smart_cover::object`: brings a smart cover to the level. That belongs to the level then.
pub struct SmartCover {
    me: Me,
}

impl Whole for SmartCover {
    const IS: u32 = is::THOUGHTLESS;

    unsafe fn new(me: Me) -> SmartCover {
        SmartCover { me }
    }

    unsafe fn does(c: *mut SmartCover, deed: Deed) -> bool {
        let me = (*c).me;
        if deed.what != What::Comes {
            return me.usual(deed);
        }
        let record = me.record(deed);
        assert!(record.is(Record::SmartCover), "a smart cover has the record of something else");
        let known = record.of::<SmartCoverFields>();
        let has_description = !known.description.text().is_empty();
        if !has_description {
            log(format!("! smart cover {} has no description", String::from_utf8_lossy(me.object.name().text())).as_bytes());
        }
        for_game::take_shape(me.object, deed.with());
        if !me.usual(deed) {
            return false;
        }
        me.object.set_in_tree(FOR_AI, false);
        if has_description {
            level_covers::bring(me.object, known, deed.with());
        }
        me.work(false);
        me.show(false, false);
        true
    }
}

/// `inside` of a zone: whether the ball touches it
pub(crate) unsafe fn holds(zone: Object, ball: &Sphere) -> bool {
    // C++ gives the zone as Rust has it, and that begins with its restrictor.
    let it = zone.part(crate::object::Kind::Restrictor).map(|zone| *zone.as_ptr().cast::<*mut Restrictor>());
    it.is_some_and(|it| xr_rs_restrictor_holds(&*it, ball))
}

exports! {
    /// Of an `XrRsRestrictor`: does the ball touch it?
    fn xr_rs_restrictor_holds(r: &Restrictor, ball: &Sphere) -> bool {
        r.zone.touches(ball)
    }
}
