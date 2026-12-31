//! An artefact, Rust as a whole ([`crate::whole`]): it comes, shines, wanders unseen until a detector finds it, is taken and let go, held in
//! the hands and activated, and may become an anomaly. From `CArtefact`, `SArtefactDetectorsSupport`, `SArtefactActivation` and the kinds
//! of artefacts. Its rules are in [`super::artefacts`], [`super::lively`] and [`super::turning`], its numbers in [`carried::Artefact`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)] // All of it works on things of C++.

use crate::items::holdable;
use super::artefacts::{self as rules, hud, Sight};
use super::lively::{Body, Frame, Lively};
use super::turning::{Look, Turning};
use crate::area::{self, target};
use crate::condition::read_immunities;
use crate::engine_device::data;
use crate::entities::for_game;
use crate::entities::fields::{ALifeCustomZoneFields, ALifeSpaceRestrictorFields, AbstractFields, Shape, ShapeFields};
use crate::game_object;
use crate::game_server::events::ev;
use crate::game_sound::item;
use crate::gear::throws;
use crate::graphics::hands as models;
use crate::handles::Particles;
use crate::items::carried::{self, Use};
use crate::items::holdable::{Held, FIRE, PRESSED, RELEASED};
use crate::items::item::Item;
use crate::items::motions::{kind as holds, Holding};
use crate::math::{Matrix, Sphere, Vec3};
use crate::mutants::settings::needed;
use crate::navigation::paths::Way;
use crate::navigation::paths_ffi;
use crate::num::atof;
use crate::object::{Kind as Part, Object};
use crate::physics::hands::{self as bodies, Contact, Toucher};
use crate::physics::objects::{Own as Listener, Updated};
use crate::senses::{Touch, Touching};
use crate::whole::{everybody, is, Deed, Kind, Me, What, Whole};
use core::ffi::{c_void, CStr};
use core::ptr::null;
use std::ffi::CString;
use std::sync::{Mutex, MutexGuard};

/// What an artefact of its kind does by itself
enum Does {
    Nothing,
    /// It is where the one is who has it.
    GoesAlong,
    Lives(Lively),
}

pub struct Artefact {
    me: Me,
    held: Held,
    /// Its thing points to it.
    own: Box<carried::Artefact>,
    does: Does,
    /// Of those that live
    sparks: Option<CString>,
    /// `m_sParticlesName`
    glitter: Option<CString>,
    /// It has all of its frames, because it is near.
    is_fast: bool,
    /// The frame in which it was put where the hands are
    placed_in: u32,
    /// Of one that only detectors find
    wanderer: Option<Wanderer>,
    turning: Option<Turning>,
    /// The world of the physics tells it of each step while it turns into an anomaly.
    steps: Updated,
    /// Those near one that jumps
    near: Touching,
}

static LISTENS: Listener = Listener { tune: |_| {}, update: |it| unsafe { Artefact::flies(it.cast()) }, forget: |_, _| {} };

/// Those that jump, by the addresses of their objects: what touches one may be another one.
static JUMPERS: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

fn jumpers() -> MutexGuard<'static, Vec<(usize, usize)>> {
    JUMPERS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether something is that near below it
fn is_near_ground(object: Object, height: f32) -> Option<f32> {
    let ignored = [object.address()];
    area::pick(object.position(), Vec3::new(0.0, -1.0, 0.0), height, target::OBJECT | target::STATIC, &ignored).map(|hit| hit.range)
}

// ---- one that only detectors find: until then it follows a path ----------------------------

/// `SArtefactDetectorsSupport`
struct Wanderer {
    force: Vec3,
    /// When it was found or has hidden
    since: u32,
    /// Null if it stays. It is there as long as the level.
    way: *const Way,
    /// The next point of it
    point: usize,
}

impl Wanderer {
    const NEW: Wanderer = Wanderer { force: Vec3::ZERO, since: 0, way: null(), point: 0 };
}

impl Artefact {
    /// `FollowByPath`
    pub(crate) unsafe fn follow(it: *mut Artefact, name: &CStr, start: i32, force: Vec3) {
        let Some(w) = &mut (*it).wanderer else { return };
        w.way = paths_ffi::find(name.to_bytes());
        if let Some(way) = w.way.as_ref() {
            w.point = way.index(start as u32).unwrap_or_else(|| panic!("the way {name:?} of an artefact has no point {start}"));
            w.force = force;
        }
    }

    unsafe fn stays(it: *mut Artefact) {
        if let Some(w) = &mut (*it).wanderer {
            w.way = null();
        }
    }

    /// `SetVisible`
    pub(crate) unsafe fn appears(it: *mut Artefact, on: bool) {
        let Artefact { me, held, .. } = *it;
        let Some(w) = &mut (*it).wanderer else { return };
        w.since = (*data()).time.global_ms;
        if on == me.object.is_visible() {
            return;
        }
        let own = &raw mut *(*it).own;
        if on {
            (*own).shine(&me.object.position());
            Artefact::is_told(it, -1);
            me.with_section(|from| (*own).call(from.ask_text(c"det_show_snd", true).unwrap_or_default(), &me.object.position()));
        } else {
            (*own).go_dark();
        }
        me.object.show(on);
        Artefact::glitters(it, on);
    }

    /// Particles on the bone for that: a sign for so many milliseconds, or -1 for ever
    unsafe fn is_told(it: *mut Artefact, millis: i32) {
        let Artefact { me, held, .. } = *it;
        me.with_section(|from| {
            let name = |key| from.ask_text(key, true).unwrap_or_default();
            let bone = models::find(me.model(), name(c"particles_bone").as_ptr());
            assert!(bone != u16::MAX, "the artefact {:?} has no bone {:?}", from.name(), name(c"particles_bone"));
            held.begin_effects(name(c"det_show_particles"), Some(bone), millis, true);
        });
    }

    /// `UpdateOnFrame`
    unsafe fn wanders(it: *mut Artefact) {
        let Artefact { me, held, .. } = *it;
        let Some(w) = &mut (*it).wanderer else { return };
        if !me.object.is_visible() {
            if let Some(way) = w.way.as_ref() {
                w.goes_on(me, way);
            }
        }
        let mut sight = Sight {
            now: (*data()).time.global_ms,
            visible: me.object.is_visible(),
            rank: (*it).own.rank,
            position: me.object.position(),
            camera: (*data()).numbers.position,
            since: w.since,
            ..Sight::default()
        };
        sight.decide();
        if sight.hides {
            Artefact::appears(it, false);
        }
        if let Some(w) = &mut (*it).wanderer {
            w.since = sight.since;
        }
        if sight.blinks {
            Artefact::is_told(it, 1000);
        }
    }
}

impl Wanderer {
    unsafe fn goes_on(&mut self, me: Me, way: &Way) {
        const NEAR_GROUND: f32 = 0.75;
        let position = me.object.position();
        let path = way.path();
        let mut to = &path.points[self.point];
        if to.link_count > 0 && rules::is_there(position, to.position) {
            let chosen = rules::choose(to.link_count as usize, None, everybody().random());
            let next = path.links[to.first_link as usize + chosen].to;
            self.point = way.index(next).unwrap_or_else(|| panic!("a way of an artefact leads to no point {next}"));
            to = &path.points[self.point];
        }
        let push = rules::push(position, to.position, me.object.speed(), self.force, || {
            is_near_ground(me.object, NEAR_GROUND).is_some_and(|range| range <= NEAR_GROUND)
        });
        if let (Some(push), Some(body)) = (push, me.object.body()) {
            bodies::pull(body, &push);
        }
    }
}

// ---- one that lives ------------------------------------------------------------------------

/// How [`Lively`] sees it
struct InLevel<'a> {
    me: Me,
    held: Held,
    body: bodies::Shell,
    sparks: Option<&'a CStr>,
}

// SAFETY of all of these: it has its body as long as it lives through a frame.
impl Body for InLevel<'_> {
    fn place(&self) -> Vec3 {
        self.me.object.position()
    }
    fn mass(&self) -> f32 {
        unsafe { bodies::shell_mass(self.body) }
    }
    fn push(&self, dir: Vec3, impulse: f32) {
        unsafe { bodies::hit(self.body, &dir, impulse) }
    }
    fn is_near_ground(&self, height: f32) -> bool {
        is_near_ground(self.me.object, height).is_some()
    }
    fn sparkle(&self) {
        if let Some(name) = self.sparks {
            unsafe { show_particles(name, true, &self.me.object.place()) };
        }
    }
    fn is_alive(&self, who: Object) -> bool {
        unsafe { self.held.is_alive(who) }
    }
    fn middle(&self, who: Object) -> Vec3 {
        unsafe { who.bounds_now().p }
    }
}

/// `once`: they end by themselves.
unsafe fn show_particles(name: &CStr, once: bool, place: &Matrix) {
    let particles = Particles::new(name, once);
    particles.move_to(place, &Vec3::ZERO);
    particles.play();
    particles.leave();
}

impl Artefact {
    /// `UpdateCLChild`
    unsafe fn lives(it: *mut Artefact) {
        let Artefact { me, held, .. } = *it;
        let is_there = match &mut (*it).does {
            Does::Nothing => return,
            Does::GoesAlong => false,
            Does::Lives(lively) => {
                let body = me.object.body().filter(|_| me.object.is_visible());
                let frame = Frame { now: held.time(), seconds: (*data()).time.delta };
                let in_level = InLevel { me, held, body: body.unwrap_or(core::ptr::null_mut()), sparks: (*it).sparks.as_deref() };
                lively.update(&in_level, body.is_some(), frame, everybody().random());
                body.is_some()
            }
        };
        if let Some(holder) = me.object.parent().filter(|_| !is_there && held.is_hidden()) {
            me.object.set_place(holder.place());
        }
    }

    unsafe fn calms_down(it: *mut Artefact) {
        if let Some(jumper) = Artefact::jumper(it) {
            jumper.calm_down();
        }
    }

    unsafe fn jumper<'a>(it: *mut Artefact) -> Option<&'a mut super::lively::Jumper> {
        if let Does::Lives(lively) = &mut (*it).does { lively.jumper() } else { None }
    }
}

/// What one that jumps feels at the moment
struct Feels {
    it: *mut Artefact,
    ball: Sphere,
}

// SAFETY: of all of these: the artefact and what is near are in the level.
impl Touch for Feels {
    fn gather(&mut self) {
        let near: Vec<_> = area::touching(self.ball.p, self.ball.r).into_iter().map(Object::address).collect();
        unsafe { (*self.it).near.set_near(&near) };
    }
    fn destroyed(&mut self, who: *mut c_void) -> bool {
        Object::new(who).is_none_or(Object::goes)
    }
    fn contact(&mut self, who: *mut c_void) -> bool {
        Object::new(who).is_some_and(|who| unsafe { (*self.it).held.is_alive(who) })
    }
    fn begin(&mut self, who: *mut c_void) {
        unsafe {
            let Some(who) = Object::new(who).filter(|&who| (*self.it).held.is_alive(who)) else { return };
            if let Some(jumper) = Artefact::jumper(self.it) {
                jumper.comes(who);
            }
        }
    }
    fn end(&mut self, who: *mut c_void) {
        let Some(who) = Object::new(who).filter(|who| who.is(Part::EntityAlive)) else { return };
        if let Some(jumper) = unsafe { Artefact::jumper(self.it) } {
            jumper.leaves(who);
        }
    }
}

/// `ObjectContactCallback` of one that jumps: it looks for somebody else then.
unsafe extern "C-unwind" fn touches(_: *mut bool, _: bool, touch: *mut Contact, _: *mut c_void, _: *mut c_void) {
    let sides = [false, true].map(|second| {
        let mut side = Toucher { holder: core::ptr::null_mut(), was_at: Vec3::ZERO, is_pushed: false };
        bodies::toucher(touch, second, &mut side).then_some(side)
    });
    let [Some(one), Some(other)] = sides else { return };
    let both = [one, other].map(|side| Object::of_holder(side.holder));
    let artefact = {
        let all = jumpers();
        let find = |object: &Object| all.iter().find(|one| one.0 == object.address() as usize).map(|one| one.1 as *mut Artefact);
        both.iter().flatten().find_map(find)
    };
    let Some(it) = artefact else { return };
    let Some(jumper) = Artefact::jumper(it).filter(|jumper| jumper.is_attacking()) else { return };
    let into = both.into_iter().flatten().find(|who| who.is(Part::EntityAlive));
    if let Some(who) = into.filter(|&who| (*it).held.is_alive(who)) {
        jumper.bump(who);
    }
}

// ---- it becomes an anomaly -----------------------------------------------------------------

impl Artefact {
    /// `ActivateArtefact`: who has it lets go of it, and it begins.
    pub(crate) unsafe fn activate(it: *mut Artefact) {
        let Artefact { me, held, .. } = *it;
        let object = me.object;
        let holder = object.parent().expect("somebody has the artefact that is activated").id();
        if (*it).turning.is_none() {
            (*it).turning = Some(me.with_section(|from| Turning::new(from, object, holder)));
        }
        (*it).own.go_dark();
        me.work(true);
        crate::whole::send_event(ev::REJECT, holder, |packet| packet.w_u16(object.id()).expect("a number"));
        if let Some(look) = (*it).turning.as_mut().map(|turning| turning.start(&object.position())) {
            Artefact::looks(it, look);
        }
    }

    unsafe fn is_turning(it: *mut Artefact) -> bool {
        (*it).turning.as_ref().is_some_and(Turning::goes_on)
    }

    unsafe fn looks(it: *mut Artefact, look: Look) {
        let Artefact { me, held, .. } = *it;
        if let Some(particles) = &look.particles {
            held.begin_effects(particles, None, look.millis, true);
        }
        if let (Some(animation), Some(moves)) = (&look.animation, moves(me)) {
            models::play_needed(moves, animation.as_ptr());
        }
    }

    unsafe fn hears_steps(it: *mut Artefact, on: bool) {
        (*it).steps.game = it.cast();
        bodies::hear_steps(&mut (*it).steps, on);
    }

    /// `UpdateActivation`
    unsafe fn turns(it: *mut Artefact) {
        let me = (*it).me;
        Artefact::hears_steps(it, true);
        let Some(turn) = (*it).turning.as_mut().and_then(|turning| turning.update((*data()).time.delta, &me.object.position())) else { return };
        if turn.is_over {
            me.work(false);
            Artefact::hears_steps(it, false);
            game_object::wants_to_go(me.object);
        }
        Artefact::looks(it, turn.look);
        if turn.spawns {
            Artefact::makes_zone(it);
        }
    }

    /// `PhDataUpdate`: after a step of the physics
    unsafe fn flies(it: *mut Artefact) {
        let object = (*it).me.object;
        let (Some(turning), Some(body)) = ((*it).turning.as_ref().filter(|turning| turning.goes_on()), object.body()) else { return };
        let lift = turning.lift(bodies::gravity());
        let down = Vec3::new(0.0, -1.0, 0.0);
        if lift != 0.0 && area::test(object.position(), down, 1.0, target::OBJECT | target::STATIC, None, object.address()) != 0 {
            bodies::pull(body, &Vec3::new(0.0, lift, 0.0));
        }
    }

    /// `SpawnAnomaly`
    unsafe fn makes_zone(it: *mut Artefact) {
        let me = (*it).me;
        let object = me.object;
        let (section, radius) = me.with_section_of_game(c"artefact_spawn_zones", |from| {
            let line = from.ask_text(object.section().c_str().unwrap_or_default(), true).unwrap_or_default().to_bytes();
            (CString::new(item(line, 0, 128)).expect("a part of a line"), atof(item(line, 1, 128)) as f32)
        });
        let Some(record) = object.make_supply(&section) else { return };
        let all = record.of::<AbstractFields>();
        (all.id_parent, all.position) = (u16::MAX, object.bounds_now().p);
        record.of::<ShapeFields>().shapes.resize(1)[0] = Shape { kind: 0, data: [[0.0, 0.0, 0.0, radius], [0.0; 4], [0.0; 4], [0.0; 4]] };
        record.of::<ALifeCustomZoneFields>().owner_id = (*it).turning.as_ref().map_or(u32::MAX, |turning| turning.owner.into());
        record.of::<ALifeSpaceRestrictorFields>().restrictor_type = NO_RESTRICTOR;
        for_game::send(record.address());
        let name = object.name();
        crate::configs::log(
            &[b"artefact [", name.text(), b"] spawned a zone [", section.to_bytes(), format!("] at [{:.6}]", me.now().0).as_bytes()].concat(),
        );
    }
}

/// `eRestrictorTypeNone`
const NO_RESTRICTOR: u8 = 0;

// ---- the rest ------------------------------------------------------------------------------

unsafe fn moves(me: Me) -> Option<models::Moves> {
    let model = me.model();
    (!model.is_null()).then(|| models::moves(model)).filter(|moves| !moves.is_null())
}

impl Artefact {
    unsafe fn own<'a>(it: *mut Artefact) -> &'a mut carried::Artefact {
        &mut (*it).own
    }

    /// `SwitchAfParticles`
    unsafe fn glitters(it: *mut Artefact, on: bool) {
        let held = (*it).held;
        match (*it).glitter.as_ref().filter(|name| !name.is_empty()) {
            Some(name) if on => held.begin_effects(name, None, -1, false),
            Some(name) => held.end_effects(name),
            None => {}
        }
    }

    unsafe fn read(it: *mut Artefact, name: &CStr) {
        let me = (*it).me;
        let own = Artefact::own(it);
        let [glitter, protects] = me.with_section_of_game(name, |from| own.read(from));
        if !glitter.is_null() {
            (*it).glitter = Some(CStr::from_ptr(glitter).to_owned());
        }
        if !protects.is_null() && me.game.has_section(CStr::from_ptr(protects)) {
            me.with_section_of_game(CStr::from_ptr(protects), |from| read_immunities(from, false, &mut own.immunities));
        }
        if let Does::Lives(lively) = &mut (*it).does {
            me.with_section_of_game(name, |from| {
                lively.read(from);
                if let Some(name) = from.ask_text(c"particle", false) {
                    (*it).sparks = Some(name.to_owned());
                }
            });
        }
    }

    unsafe fn comes(it: *mut Artefact, deed: Deed) -> bool {
        let Artefact { me, held, .. } = *it;
        if me.with_section(|from| needed(from, c"can_be_controlled")) {
            (*it).wanderer = Some(Wanderer::NEW);
        }
        let is_there = me.usual(deed);
        Artefact::glitters(it, true);
        Artefact::own(it).shine(&me.object.position());
        if let Some(moves) = moves(me).filter(|&moves| models::motion(moves, c"idle".as_ptr()) != u32::MAX) {
            models::play_needed(moves, c"idle".as_ptr());
        }
        (*it).is_fast = false;
        held.set_state(hud::HIDDEN);
        if is_there {
            Artefact::calms_down(it);
            if matches!(me.kind, Kind::BlackGraviArtefact) {
                let mut place = Matrix::scale(Vec3::splat(0.7));
                place.c = me.object.position();
                show_particles(c"anomaly\\galantine", false, &place);
            }
        }
        is_there
    }

    /// `net_Destroy`
    unsafe fn goes(it: *mut Artefact, deed: Deed) {
        (*it).me.usual(deed);
        Artefact::own(it).leave();
        Artefact::hears_steps(it, false);
        (*it).turning = None;
        (*it).wanderer = None;
        Artefact::calms_down(it);
    }

    /// `UpdateWorkload`
    unsafe fn works(it: *mut Artefact) {
        let Artefact { me, held, .. } = *it;
        held.drift_effects();
        Artefact::own(it).light_follows(&me.object.position());
        if Artefact::is_turning(it) {
            Artefact::turns(it);
        } else if !(*held.item).is_on {
            Artefact::lives(it);
        }
    }

    unsafe fn thinks(it: *mut Artefact) {
        let Artefact { me, .. } = *it;
        let is_near = || {
            let ball = me.object.bounds_now();
            rules::is_fast((*data()).numbers.position, ball.p, ball.r)
        };
        let is_fast = me.object.parent().is_none() && is_near();
        (*it).is_fast = is_fast;
        if !is_fast {
            Artefact::works(it);
        }
        // It may have been taken meanwhile.
        if me.object.parent().is_none() {
            Artefact::wanders(it);
        }
        if let Some(reach) = Artefact::jumper(it).map(|jumper| jumper.reach()) {
            let ball = Sphere::new(me.object.position(), reach);
            (*it).near.update(&mut Feels { it, ball }, (*data()).time.global_ms);
        }
    }

    // ---- in the hands ----

    /// `UpdateXForm`: where others see it
    unsafe fn follows_hands(it: *mut Artefact) {
        let Artefact { me, held, .. } = *it;
        let frame = (*data()).frame;
        if core::mem::replace(&mut (*it).placed_in, frame) == frame || (*held.item).is_on {
            return;
        }
        let Some((holder, bones)) = Item::holder(held.item) else { return };
        let body = models::bones(holder.visual().cast());
        let is_player = holder.is(Part::Actor);
        let place = |bone: i32| {
            if !is_player {
                return *models::bone(body, bone as u16);
            }
            let mut place = Matrix::IDENTITY;
            models::alone(body, bone as u16, u8::MAX, false, &mut place);
            place
        };
        let (one, other) = (place(bones[2]), place(bones[1]));
        let in_hands = throws::held(one.c, other.c, other.j);
        me.object.set_place(holder.place().mul_43(&in_hands).mul(&(*held.item).offset));
    }

    unsafe fn enters(it: *mut Artefact, state: u32, before: u32) {
        let hand = (*it).held.hand;
        match state {
            hud::SHOWING => {
                hand.take(); // if it is the player's
                hand.play_so(c"anm_show", state, 1.0, false, true);
            }
            hud::IDLE => hand.play_idle(),
            hud::ACTIVATING => hand.play_so(c"anm_activate", state, 1.0, true, false),
            hud::HIDING if before != state => hand.play_so(c"anm_hide", state, 1.0, true, false),
            _ => {}
        }
    }

    unsafe fn motion_ended(it: *mut Artefact, state: u32) {
        let Artefact { me, held, .. } = *it;
        let next = rules::after_animation(state, me.object.is_local());
        if next == hud::NONE {
            return;
        }
        held.hand.switch_to(next);
        if let (hud::ACTIVATING, Some(holder)) = (state, me.object.parent()) {
            crate::whole::send_event(ev::ACTIVATE_ARTEFACT, holder.id(), |packet| packet.w_u16(me.object.id()).expect("a number"));
        }
    }

    unsafe fn hears_key(it: *mut Artefact, deed: Deed) -> bool {
        let Artefact { me, held, .. } = *it;
        let flags = *deed.answer::<u32>();
        let can = deed.which == FIRE && Artefact::own(it).makes_zone;
        let next = rules::after_key((*held.state).state, flags & PRESSED != 0, flags & RELEASED != 0, can);
        if next == hud::NONE {
            return me.usual(deed);
        }
        held.hand.switch_to(next);
        true
    }

    unsafe fn is_hit(it: *mut Artefact, deed: Deed) -> bool {
        let mut blow = *deed.blow();
        if let Does::Lives(lively) = &mut (*it).does {
            if lively.wake(blow.impulse) {
                blow.impulse = 0.0; // so that a shot does not change its way
            }
        }
        (*it).me.usual(Deed::hit_with(&mut blow))
    }
}

impl Artefact {
    /// What scripts read and change of it
    pub(crate) unsafe fn for_scripts<'a>(it: *mut Artefact) -> &'a mut carried::Artefact {
        &mut (*it).own
    }
}

impl Whole for Artefact {
    const IS: u32 = is::WITHOUT_SHADOW;
    const WANTS: u32 = What::Reads.bit() | What::AfterTaken.bit() | What::Forgets.bit() | holdable::WANTS;

    unsafe fn new(me: Me) -> Artefact {
        let held = Held::with(me, core::ptr::null_mut());
        let thing = &mut (*held.item).thing;
        let own = Box::new(carried::Artefact::new());
        (thing.is, thing.of, thing.immunities) = (Use::Artefact, (&raw const *own).cast(), &raw const own.immunities);
        let does = match me.kind {
            Kind::BastArtefact => Does::Lives(Lively::Jumps(Default::default())),
            Kind::MercuryBall => Does::Lives(Lively::Rolls(Default::default())),
            Kind::GraviArtefact => Does::Lives(Lively::Hovers(Default::default())),
            Kind::BlackGraviArtefact => Does::Lives(Lively::sparkling()),
            Kind::ElectricBall => Does::GoesAlong,
            _ => Does::Nothing,
        };
        Artefact {
            me,
            held,
            own,
            does,
            sparks: None,
            glitter: None,
            is_fast: false,
            placed_in: u32::MAX,
            wanderer: None,
            turning: None,
            steps: Updated::of(&LISTENS),
            near: Touching::default(),
        }
    }

    unsafe fn held(it: *mut Artefact) -> Option<Held> {
        Some((*it).held)
    }

    unsafe fn does(it: *mut Artefact, deed: Deed) -> bool {
        let Artefact { me, held, .. } = *it;
        match deed.what {
            What::Reads => {
                me.usual(deed);
                Artefact::read(it, deed.text());
            }
            What::Comes => return Artefact::comes(it, deed),
            What::Goes => Artefact::goes(it, deed),
            What::AfterTaken => {
                me.usual(deed);
                Artefact::own(it).go_dark();
                Artefact::glitters(it, false);
                Artefact::stays(it);
            }
            What::BeforeLetGo => {
                me.usual(deed);
                Artefact::own(it).shine(&me.object.position());
                Artefact::glitters(it, true);
            }
            What::Frame => {
                me.usual(deed);
                if (*it).is_fast || (*it).turning.is_some() {
                    Artefact::works(it);
                }
            }
            What::Think => {
                me.usual(deed);
                Artefact::thinks(it);
            }
            What::Hit => return Artefact::is_hit(it, deed),
            What::Forgets => {
                (*it).near.forget(&mut Feels { it, ball: Sphere::default() }, deed.with());
                me.usual(deed);
                if let (Some(jumper), Some(who)) = (Artefact::jumper(it), Object::new(deed.with())) {
                    jumper.forget(who);
                }
            }
            What::Useful => {
                if let Some(jumper) = Artefact::jumper(it) {
                    return jumper.is_calm();
                }
                return me.usual(deed);
            }
            What::CanTake => return me.usual(deed) && !Artefact::is_turning(it),
            What::GetsBody => {
                me.usual(deed);
                if Artefact::jumper(it).is_some() {
                    let mut all = jumpers();
                    all.retain(|one| one.1 != it as usize);
                    all.push((me.object.address() as usize, it as usize));
                    drop(all);
                    bodies::tell_touch(me.shell(), Some(touches));
                    bodies::hush_level(me.shell());
                }
            }

            What::Key => return Artefact::hears_key(it, deed),
            What::StateComes => {
                let before = *deed.answer::<u32>();
                me.usual(deed);
                Artefact::enters(it, deed.which, before);
            }
            What::MotionEnds => Artefact::motion_ended(it, deed.which),
            What::Raised => {
                held.hand.switch_to(hud::SHOWING);
                held.stay_in(hud::IDLE);
            }
            What::Looks => {
                me.usual(deed);
                (*deed.answer::<Holding>()).kind = holds::ARTEFACT;
            }
            What::FollowsHands => Artefact::follows_hands(it),
            _ => return me.usual(deed),
        }
        true
    }
}

impl Drop for Artefact {
    fn drop(&mut self) {
        // SAFETY: nobody else has it any more.
        unsafe { bodies::hear_steps(&mut self.steps, false) };
        let me = &raw const *self as usize;
        jumpers().retain(|one| one.1 != me);
    }
}

// ---- for scripts, detectors and the player: src/xrGame/Artefact.h ----

impl Artefact {
    /// Its body goes to another place, if it has one.
    pub(crate) unsafe fn put(it: *mut Artefact, to: Vec3) {
        let object = (*it).me.object;
        if let Some(body) = object.body() {
            let place = Matrix::translate(to);
            object.set_place(place);
            bodies::put(body, &place);
        }
    }
}

/// What one that jumps feels near it
pub(crate) unsafe fn felt(object: Object) -> Option<Vec<Object>> {
    let it = object.part(Part::Artefact)?.cast::<Artefact>().as_ptr();
    Artefact::jumper(it)?;
    Some((*it).near.all().into_iter().filter_map(Object::new).collect())
}

/// What a detector sees of one: where it is, its rank, whether somebody has it, and whether it is not seen until somebody finds it
pub(crate) unsafe fn seen(object: Object) -> (Vec3, i32, bool, bool) {
    let it = object.part(Part::Artefact).expect("an artefact that was found").cast::<Artefact>().as_ptr();
    (object.position(), (*Artefact::own(it)).rank.into(), object.parent().is_some(), (*it).wanderer.is_some())
}

/// Somebody has found it.
pub(crate) unsafe fn is_found(object: Object) {
    if let Some(it) = object.part(Part::Artefact) {
        Artefact::appears(it.cast().as_ptr(), true);
    }
}

