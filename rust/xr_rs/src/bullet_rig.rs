//! The bullets for the rig in `oracle/bullets`, which compares them with the engine's old C++: its game is made up in C++, behind a table of
//! functions, and it asks for one bullet after the other. In the game it is [`crate::shots`] that does this.

use crate::area::{Found, Object, RayDefs};
use crate::bullet::{fly_all, place_on_bone, Bullet, Center, Game, Impact, Level, Material, Meeting, Odds, Person, Surface};
use crate::bullet_list::{fire, update, Bullets, Event, Shot, Tracer, FIRE_WOUND};
use crate::gear::blasts::one_of;
use crate::items::carried::Text;
use crate::math::random::Random;
use crate::math::sphere::Sphere;
use crate::math::{Matrix, Vec3};
use crate::stop::{self, until_thrown};
use crate::weather_config::{Config, Section};
use core::ffi::{c_char, c_void, CStr};

/// `XrRsBulletCalls`: the C++ functions behind [`Game`]
#[repr(C)]
pub struct Calls {
    /// Returns whether something was hit. The range of the first hit is only written if there is one.
    ray_query: unsafe extern "C" fn(*mut c_void, *const RayDefs, OnObject, OnHit, *mut c_void, *mut f32) -> i32,
    id: unsafe extern "C" fn(*mut c_void, Object) -> u32,
    person: unsafe extern "C" fn(*mut c_void, Object, *mut Person),
    odds: unsafe extern "C" fn(*mut c_void, Object, *const Bullet, *mut Odds),
    form_ray: unsafe extern "C" fn(*mut c_void, Object, *const RayDefs) -> i32,
    whine_plays: unsafe extern "C" fn(*mut c_void, i32) -> i32,
    whine: unsafe extern "C" fn(*mut c_void, i32, u16, *const Vec3),
    random: unsafe extern "C" fn(*mut c_void) -> *mut Random,
    c_rand: unsafe extern "C" fn(*mut c_void) -> i32,
    material: unsafe extern "C" fn(*mut c_void, u32, *mut Material),
    /// -1 if the object has no bones.
    bone_material: unsafe extern "C" fn(*mut c_void, Object, i32) -> i32,
    surface: unsafe extern "C" fn(*mut c_void, Object, i32, *const Vec3, *const Vec3, f32, *mut Surface),
    bone_center: unsafe extern "C" fn(*mut c_void, Object, i32, *mut Center),
    /// Tells the scripts of a hit. Not 0 if one threw, here and in `moved`.
    hit: unsafe extern "C" fn(*mut c_void, *const Bullet, *const Vec3, *const Found, u32) -> i32,
    moved: unsafe extern "C" fn(*mut c_void, *const Bullet) -> i32,
}

type OnObject = unsafe extern "C" fn(*mut c_void, *const RayDefs, Object) -> i32;
type OnHit = unsafe extern "C" fn(*mut c_void, *const Found) -> i32;

struct CGame<'a> {
    calls: &'a Calls,
    ctx: *mut c_void,
    whines: i32,
    events: Vec<Event>,
}

// The safety of all of these rests on the C++ side keeping to the header.
impl Game for CGame<'_> {
    fn ray_query(&mut self, ray: &RayDefs, meet: &mut dyn FnMut(&mut Self, Meeting) -> bool) -> (bool, Option<f32>) {
        struct State<'g, 'c, 'm> {
            game: &'g mut CGame<'c>,
            meet: &'m mut dyn FnMut(&mut CGame<'c>, Meeting) -> bool,
            kept: stop::Kept,
        }
        unsafe extern "C" fn on_object(state: *mut c_void, ray: *const RayDefs, o: Object) -> i32 {
            let state = &mut *state.cast::<State>();
            state.kept.go_on(|| (state.meet)(state.game, Meeting::Object(&*ray, o)))
        }
        unsafe extern "C" fn on_hit(state: *mut c_void, hit: *const Found) -> i32 {
            let state = &mut *state.cast::<State>();
            state.kept.go_on(|| (state.meet)(state.game, Meeting::Hit(&*hit)))
        }
        let (query, ctx) = (self.calls.ray_query, self.ctx);
        let mut state = State { game: self, meet, kept: stop::Kept::default() };
        let mut first = f32::NAN;
        let any = unsafe { query(ctx, ray, on_object, on_hit, (&raw mut state).cast(), &mut first) } != 0;
        state.kept.resume();
        (any, any.then_some(first))
    }
    fn id(&mut self, o: Object) -> u16 {
        unsafe { (self.calls.id)(self.ctx, o) as u16 }
    }
    fn person(&mut self, o: Object) -> Person {
        let mut r = Person { kind: 0, bounds: Sphere { p: Vec3::ZERO, r: 0.0 }, place: Matrix::IDENTITY };
        unsafe { (self.calls.person)(self.ctx, o, &mut r) };
        r
    }
    fn odds(&mut self, o: Object, b: &Bullet) -> Odds {
        let mut r = Odds::default();
        unsafe { (self.calls.odds)(self.ctx, o, b, &mut r) };
        r
    }
    fn form_ray(&mut self, o: Object, ray: &RayDefs) -> bool {
        unsafe { (self.calls.form_ray)(self.ctx, o, ray) != 0 }
    }
    /// `PlayWhineSound`
    fn whine(&mut self, b: &mut Bullet, at: Vec3) {
        if self.whines == 0 || b.hit_type != FIRE_WOUND || (b.whine >= 0 && unsafe { (self.calls.whine_plays)(self.ctx, b.whine) } != 0) {
            return;
        }
        let whines = self.whines;
        b.whine = self.random().rand_i_range(0, whines);
        unsafe { (self.calls.whine)(self.ctx, b.whine, b.parent, &at) }
    }
    fn random(&mut self) -> &mut Random {
        unsafe { &mut *(self.calls.random)(self.ctx) }
    }
    fn c_rand(&mut self) -> i32 {
        unsafe { (self.calls.c_rand)(self.ctx) }
    }
    fn material(&mut self, index: u16) -> Material {
        let mut r = Material::default();
        unsafe { (self.calls.material)(self.ctx, index.into(), &mut r) };
        r
    }
    fn bone_material(&mut self, o: Object, bone: i32) -> Option<u16> {
        u16::try_from(unsafe { (self.calls.bone_material)(self.ctx, o, bone) }).ok()
    }
    fn surface(&mut self, o: Object, bone: i32, start: Vec3, dir: Vec3, range: f32) -> Surface {
        let mut r = Surface::default();
        unsafe { (self.calls.surface)(self.ctx, o, bone, &start, &dir, range, &mut r) };
        r
    }
    fn bone_center(&mut self, o: Object, bone: i32) -> Center {
        let mut r = Center { result: 0, center: Vec3::ZERO };
        unsafe { (self.calls.bone_center)(self.ctx, o, bone, &mut r) };
        r
    }
    fn hit_begins(&mut self, b: &mut Bullet, at: Vec3, hit: &Found, material: u16) {
        self.events.push(Event::hit(b, at, hit, material));
        stop::if_thrown(unsafe { (self.calls.hit)(self.ctx, b, &at, hit, material.into()) } != 0)
    }
    fn hit_ends(&mut self, impact: &Impact) {
        if let Some(event) = self.events.last_mut() {
            (event.force, event.normal, event.repeated) = (impact.force, impact.normal, impact.repeated);
        }
    }
    fn moved(&mut self, b: &Bullet) {
        stop::if_thrown(unsafe { (self.calls.moved)(self.ctx, b) } != 0)
    }
    fn gone(&mut self, b: &mut Bullet, place: u16) {
        self.events.push(Event::gone(b, place));
    }
}


// The safety of all of these rests on the C++ side keeping to the header.

