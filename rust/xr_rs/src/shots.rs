//! The bullets of the level that is played: `CBulletManager` and `CTracer` from `src/xrGame/Level_Bullet_Manager.cpp`,
//! `Level_bullet_manager_firetrace.cpp` and `Tracer.cpp`. What they ask of the world while they fly, what a hit does, what scripts are told
//! and what is seen of them. How they fly is in [`crate::bullet`], and the list of them in [`crate::bullet_list`].
//!
//! Weapons fire on the main thread and bullets fly on another one, so all of it is under one lock. Scripts are called under it and may fire
//! more, on the same thread: nothing here is borrowed over a call to them.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::area::{self, Found, RayDefs};
use crate::bullet::{flags, fly_all, place_on_bone, Bullet, Center, Force, Game, Impact, Level, Material, Meeting, Odds, Person, Surface};
use crate::bullet_list::{fire, update, Bullets, Event, Shot, Tracer, FIRE_WOUND};
use crate::collide_form::{pick_bone, Form};
use crate::crews::is_alive;
use crate::crosshair::{xr_rs_tracer_glow, xr_rs_tracer_trace};
use crate::engine_core::lock::GameLock;
use crate::engine_core::say::say;
use crate::engine_settings::hit_modifier;
use crate::engine_device::data;
use crate::game_settings::{flags::AF_USE_TRACERS, g_allow_silencer_hide_tracer, g_render_short_tracers, psActorFlags};
use crate::gear::blasts::{facing, one_of, power, told_place};
use crate::graphics::hands as models;
use crate::graphics::marking::{mark_level, mark_object};
use crate::graphics::kept_shaders::xr_rs_ui_shader;
use crate::graphics::painter::ShaderRef;
use crate::graphics::picture_list::*;
use crate::handles::Sound;
use crate::hit::{Blow, PackedPlace};
use crate::level_space;
use crate::player::Player;
use crate::items::gun::Arm;
use crate::items::owner::Owner;
use crate::materials::{self, xr_rs_materials_meet};
use crate::math::random::{Random, Shared};
use crate::math::sphere::Sphere;
use crate::math::{Matrix, Vec3};
use crate::mutants::beast::gets_marks;
use crate::mutants::settings::{if_there, needed};
use crate::num::scan_ints;
use crate::object::{Kind, Object};
use crate::reactions::shown;
use crate::scripts::bind::offer::{Answer, New, Pointer, Text};
use crate::scripts::calls::Function;
use crate::scripts::lua::{lua, State};
use crate::things::{owner, viewer};
use crate::weather_config::Section;
use crate::whole::{self, everybody};
use core::cell::{Cell, RefCell, UnsafeCell};
use core::ffi::{c_char, c_int, c_void, CStr};
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::ffi::CString;

type RawObject = *mut c_void;

/// Milliseconds since the start and since the last frame, and the number of the frame
fn now() -> (u32, u32, u32) {
    // SAFETY: it stays, and only numbers are read.
    unsafe {
        let device = data();
        (
            (&raw const (*device).time.global_ms).read_volatile(),
            (&raw const (*device).time.delta_ms).read_volatile(),
            (&raw const (*device).frame).read_volatile(),
        )
    }
}

/// The weapon with this number, if it is there
fn weapon(id: u16) -> Option<Arm> {
    // SAFETY: there is a level.
    unsafe { whole::game().find_any(id) }.and_then(Arm::of)
}

extern "C" {
    /// That of C, which the game has always taken for this
    fn rand() -> c_int;
}

/// How they are drawn: `CTracer`
struct Look {
    shader: Option<ShaderRef>,
    colors: Vec<u32>,
    glow_size: f32,
    length: f32,
}

/// Those of one level
struct Shots {
    bullets: Bullets,
    whines: Vec<Sound>,
    look: Look,
    /// `bullet_velocity_time_factor`: how much faster time goes for bullets
    time_factor: f32,
}

struct Place {
    lock: GameLock,
    it: UnsafeCell<*mut Shots>,
}
// SAFETY: everything in it is under the lock, but for the start and the end of a level, when nothing flies.
unsafe impl Sync for Place {}
static PLACE: Place = Place { lock: GameLock::new(), it: UnsafeCell::new(null_mut()) };

/// `SBullet::bulletCount`: of all levels
static COUNT: AtomicU32 = AtomicU32::new(0);

fn shots() -> *mut Shots {
    // SAFETY: only written while a level begins or ends
    unsafe { *PLACE.it.get() }
}

fn bullets() -> *mut Bullets {
    // SAFETY: there is a level.
    unsafe { &raw mut (*shots()).bullets }
}

const NOBODY: u16 = u16::MAX;

/// What scripts get told of a bullet: a table
struct Told<'a> {
    bullet: &'a Bullet,
    at: Vec3,
    dir: Vec3,
    way: f32,
    target: u16,
    material: *const c_char,
    element: i32,
}

impl Answer for Told<'_> {
    unsafe fn give(self, l: *mut State) -> c_int {
        unsafe fn set(l: *mut State, name: &CStr, value: impl Answer) {
            (lua().pushstring)(l, name.as_ptr());
            value.give(l);
            (lua().rawset)(l, -3);
        }
        let b = self.bullet;
        (lua().createtable)(l, 0, 12);
        set(l, c"position", New(self.at));
        set(l, c"direction", New(self.dir));
        set(l, c"speed", b.speed);
        set(l, c"distance", self.way);
        set(l, c"section", Text(b.cartridge));
        set(l, c"bullet_id", f64::from(b.id));
        set(l, c"weapon_id", f64::from(b.weapon));
        set(l, c"parent_id", f64::from(b.parent));
        set(l, c"target_id", f64::from(self.target));
        set(l, c"material", Text(self.material));
        set(l, c"life_time", b.life);
        set(l, c"element", f64::from(self.element));
        1
    }
}

/// # Safety
/// Scripts are open.
unsafe fn tell(function: &[u8], what: Told) {
    if let Some(function) = Function::find(function) {
        function.call((what,));
    }
}

impl Bullet {
    /// Nothing is hit
    fn told(&self, at: Vec3, dir: Vec3, way: f32) -> Told<'_> {
        Told { bullet: self, at, dir, way, target: NOBODY, material: null(), element: -1 }
    }
}

/// The world while they fly
struct World {
    whines: i32,
    events: Vec<Event>,
    hits: Vec<Found>,
}

fn object(o: RawObject) -> Object {
    Object::new(o).expect("bullets ask about something that they have met")
}

// SAFETY of all these: objects stay while bullets fly, as the thread that takes them away waits for this one.
impl Game for World {
    fn ray_query(&mut self, ray: &RayDefs, meet: &mut dyn FnMut(&mut Self, Meeting) -> bool) -> (bool, Option<f32>) {
        // One of the two is called at a time, and neither while the other is.
        let me = RefCell::new((self, meet));
        let first = Cell::new(None);
        let count = area::query(
            ray,
            null_mut(),
            &mut |ray, o| {
                let (world, meet) = &mut *me.borrow_mut();
                meet(world, Meeting::Object(ray, o))
            },
            &mut |hit| {
                first.set(first.get().or(Some(hit.range)));
                let (world, meet) = &mut *me.borrow_mut();
                meet(world, Meeting::Hit(hit))
            },
        );
        (count != 0, first.get())
    }

    fn id(&mut self, o: RawObject) -> u16 {
        object(o).id()
    }

    fn person(&mut self, o: RawObject) -> Person {
        const ACTOR: u32 = 1;
        const STALKER: u32 = 2;
        let nobody = Person { kind: 0, bounds: Sphere { p: Vec3::ZERO, r: 0.0 }, place: Matrix::IDENTITY };
        let who = object(o);
        let kind = match () {
            () if who.is(Kind::Actor) => ACTOR,
            () if who.is(Kind::Stalker) => STALKER,
            () => 0,
        };
        let kind = if kind != 0 && is_alive(who) { kind } else { 0 };
        let form = unsafe { Form::of(object(o).shape()) };
        match form.filter(|form| kind != 0 && form.kind() == Some(area::Form::Object)) {
            Some(form) => Person { kind, bounds: form.sphere(), place: object(o).place() },
            None => nobody,
        }
    }

    fn odds(&mut self, o: RawObject, b: &Bullet) -> Odds {
        // SAFETY: there is a level, and `o` is the actor.
        unsafe {
            let shooter = whole::game().find_any(b.parent).filter(|who| who.is(Kind::Stalker));
            let skill = shooter.and_then(|who| Owner::of(who)).map_or(1.0, |who| Owner::who(who).character().hit_probability);
            let weapon = weapon(b.weapon);
            let chance = match weapon {
                Some(weapon) => weapon.hit_chance(),
                None => Player::of(object(o)).map_or(0.0, |player| player.update().hit_probability),
            };
            Odds { skill, chance, has_weapon: weapon.is_some().into() }
        }
    }

    fn form_ray(&mut self, o: RawObject, ray: &RayDefs) -> bool {
        self.hits.clear();
        unsafe { Form::of(object(o).shape()).is_some_and(|form| form.ray(ray, &mut self.hits)) }
    }

    /// `PlayWhineSound`
    fn whine(&mut self, b: &mut Bullet, at: Vec3) {
        // The sounds stay the same while a level is played, so they may be borrowed here.
        let whines = unsafe { &(*shots()).whines };
        if self.whines == 0 || b.hit_type != FIRE_WOUND || (b.whine >= 0 && whines[b.whine as usize].plays()) {
            return;
        }
        b.whine = random().rand_i_range(0, self.whines);
        unsafe {
            let who = whole::game().find_any(b.parent);
            whines[b.whine as usize].play_from(who.map_or(null_mut(), Object::address), &at, 0);
        }
    }

    fn random(&mut self) -> &mut Random {
        random()
    }

    fn c_rand(&mut self) -> i32 {
        unsafe { rand() }
    }

    fn material(&mut self, index: u16) -> Material {
        const NO_RICOCHET: u32 = 1 << 13;
        materials::at(index).map_or(Material::default(), |material| {
            let n = material.numbers();
            Material { armor: n.shoot, density: n.density, no_ricochet: (n.flags & NO_RICOCHET != 0).into() }
        })
    }

    fn bone_material(&mut self, o: RawObject, bone: i32) -> Option<u16> {
        unsafe { bones(object(o)).map(|bones| models::material(bones, bone as u16)) }
    }

    fn surface(&mut self, o: RawObject, bone: i32, start: Vec3, dir: Vec3, range: f32) -> Surface {
        const HIT: u32 = 1;
        const MISSED: u32 = 2;
        let o = object(o);
        // `BulletCheckVisual`: a byte, at any address
        if !unsafe { (&raw const (*o.state()).bullets_ask_model).read_unaligned() } {
            return Surface::default();
        }
        match unsafe { pick_bone(o.visual(), &o.place(), bone as u16, start, dir, range) } {
            Some(range) => Surface { result: HIT, range },
            None => Surface { result: MISSED, range: 0.0 },
        }
    }

    fn bone_center(&mut self, o: RawObject, bone: i32) -> Center {
        let form = unsafe { Form::of(object(o).shape()) };
        match form.and_then(|form| form.element_center(bone as u16)) {
            None => Center { result: 0, center: Vec3::ZERO },
            Some(None) => Center { result: 1, center: Vec3::ZERO },
            Some(Some(center)) => Center { result: 2, center },
        }
    }

    fn hit_begins(&mut self, b: &mut Bullet, at: Vec3, hit: &Found, material: u16) {
        self.events.push(Event::hit(b, at, hit, material));
        unsafe {
            if let Some(function) = Function::find(b"_g.CBulletManager__ObjectHit") {
                let whom = Object::new(hit.object).map_or(Pointer(null_mut()), |whom| whom.for_scripts());
                function.call((Text(b.cartridge), whom, New(at), New(b.dir), Text(name_of(material)), b.speed, f64::from(b.weapon)));
            }
        }
    }

    fn hit_ends(&mut self, impact: &Impact) {
        if let Some(event) = self.events.last_mut() {
            (event.force, event.normal, event.repeated) = (impact.force, impact.normal, impact.repeated);
        }
    }

    fn moved(&mut self, b: &Bullet) {
        unsafe { tell(b"_G.CBulletOnUpdate", b.told(b.pos, b.dir, b.fly_dist)) }
    }

    fn gone(&mut self, b: &mut Bullet, place: u16) {
        self.events.push(Event::gone(b, place));
    }
}

/// The dice of the engine
fn random<'a>() -> &'a mut Random {
    const _: () = assert!(size_of::<Shared>() == size_of::<Random>());
    // SAFETY: both are one number, and always there.
    unsafe { &mut *everybody().random_unlocked() }
}

/// Of a material. Null if there is none
fn name_of(material: u16) -> *const c_char {
    materials::at(material).map_or(null(), materials::Material::name)
}

/// Those of its model, if it has any
unsafe fn bones(o: Object) -> Option<models::Bones> {
    let visual = o.visual();
    if visual.is_null() {
        return None;
    }
    Some(models::bones(visual.cast())).filter(|bones| !bones.is_null())
}

impl Shots {
    fn new() -> Shots {
        let config = unsafe { whole::config() };
        let from = Section::new(&config, c"bullet_manager");
        let table = from.other(c"tracers_color_table");
        let name = |line| from.ask_text(line, true).unwrap_or_default();
        // SAFETY: two texts
        let shader = unsafe { ShaderRef::taken(xr_rs_ui_shader(name(c"tracer_shader").as_ptr(), name(c"tracer_texture").as_ptr(), true)) };
        // `r_color`: red, green, blue and how much covers, which is 255 if it is not there
        let color = |i| {
            let line = CString::new(format!("color_{i}")).ok()?;
            let mut c = [0, 0, 0, 255];
            scan_ints(table.ask_text(&line, false)?.to_bytes(), &mut c);
            let [r, g, b, a] = c.map(|x| x as u32 & 0xff);
            Some(a << 24 | r << 16 | g << 8 | b)
        };
        let look = Look {
            shader,
            colors: (0..255).map_while(color).collect(),
            glow_size: needed(&from, c"fire_circle_k"),
            length: if_there(&from, c"tracer_length_k").unwrap_or(1.0),
        };
        Shots { bullets: Bullets::default(), whines: Vec::new(), look, time_factor: 1.0 }
    }

    /// `Load`
    fn read(&mut self) {
        let config = unsafe { whole::config() };
        if let Some(factor) = self.bullets.read(&Section::new(&config, c"bullet_manager")) {
            self.time_factor = factor;
        }
        // Those that are heard are heard to their end.
        self.whines.drain(..).for_each(Sound::leave);
        self.whines = self.bullets.whines.iter().map(|name| Sound::new(name)).collect();
    }
}

/// `CBulletManager::Add`: a bullet or a splinter leaves. It gets its number and the time.
///
/// # Safety
/// There is a level, and what the shot names is there.
pub unsafe fn shoot(shot: &mut Shot) {
    let _held = PLACE.lock.hold();
    shot.id = COUNT.fetch_add(1, Relaxed);
    (shot.frame, shot.time) = {
        let (time, _, frame) = now();
        (frame, time)
    };
    let numbers = &*shot.numbers;
    // A weapon with a silencer hides its tracers, if the player wants that and the weapon or the round does not say otherwise.
    if numbers.tracer_silenced == 0 && g_allow_silencer_hide_tracer.get() != 0 {
        (shot.is_silenced, shot.shows_silenced) = weapon(shot.weapon).map_or((false, false), Arm::silences);
    }
    let bullet = fire(shot, numbers);
    (*bullets()).add(bullet);
    tell(b"_G.CBulletOnInit", bullet.told(shot.pos, shot.dir, 0.0));
}

/// `UpdateWorkload`: they fly, for as long as the last frame took.
pub(crate) unsafe fn work() {
    let _held = PLACE.lock.hold();
    let Some(level) = area::level() else { return };
    let bounds = level_space::bounds();
    let level = Level { min: bounds.min, max: bounds.max, verts: level.verts().as_ptr(), tris: level.tris().as_ptr() };
    let whines = (&(*shots()).whines).len() as i32;
    update(bullets(), level, now().1, (*shots()).time_factor, |world, flying, time| {
        let mut game = World { whines, events: Vec::new(), hits: Vec::new() };
        fly_all(&mut game, world, flying, time);
        (game.events, true)
    });
}

/// `CommitEvents`: at the start of a frame, what has happened to them while they flew
pub(crate) unsafe fn play() {
    let count = (&(*bullets()).events).len();
    if count > 1000 {
        say(format!("! too many bullets during single frame: {count}").as_bytes());
    }
    let mut i = 0;
    // What is called here may clear them all.
    while let Some(event) = (&(*bullets()).events).get(i).copied() {
        i += 1;
        let bullet = &event.bullet;
        let at = told_place(event.point, bullet.pos);
        if event.is_gone {
            let _held = PLACE.lock.hold();
            tell(b"_G.CBulletOnRemove", bullet.told(at, bullet.dir, bullet.fly_dist));
            (*bullets()).remove(event.place as usize);
            continue;
        }
        let hit = event.hit;
        let whom = Object::new(hit.object);
        {
            let _held = PLACE.lock.hold();
            tell(
                b"_G.CBulletOnImpact",
                Told {
                    target: whom.map_or(NOBODY, Object::id),
                    material: name_of(event.material),
                    element: hit.element,
                    ..bullet.told(at, bullet.dir, bullet.fly_dist + hit.range)
                },
            );
        }
        match whom {
            Some(whom) => strike(&event, whom),
            None => mark(&event, None, true),
        }
    }
    (*bullets()).events.clear();
}

/// `FireShotmark`: what is seen and heard where a bullet hits
unsafe fn mark(event: &Event, whom: Option<Object>, is_shown: bool) {
    const DYNAMIC: u32 = 1 << 8;
    let bullet = &event.bullet;
    let pair = xr_rs_materials_meet(bullet.material, event.material).as_ref();
    let marks = pair.filter(|_| is_shown).map_or(&[][..], materials::Meeting::marks);
    let dir = match whom {
        Some(whom) => {
            // None on the player himself
            if owner().is_some_and(|player| player.id() == whom.id()) {
                return;
            }
            if !marks.is_empty() {
                let from = bullet.pos.mad(bullet.dir, event.hit.range - 0.01);
                mark_object(marks, whom, &from, &bullet.dir, bullet.wallmark_size);
            }
            bullet.dir.neg()
        }
        None => {
            if !marks.is_empty() {
                mark_level(marks, &event.point, bullet.wallmark_size, event.hit.element);
            }
            event.normal
        }
    };
    let (sounds, particles) = pair.map_or((&[][..], &[][..]), |pair| (pair.collision_sounds(), pair.dust()));
    let sound = one_of(sounds.len() as u32, random());
    if sound >= 0 && is_shown {
        let who = whole::game().find_any(bullet.parent).map_or(null_mut(), Object::address);
        sounds[sound as usize].play_by_at(who, &event.point);
    }
    let particles = usize::try_from(one_of(particles.len() as u32, random())).ok().filter(|_| is_shown).map(|i| particles[i]);
    let is_static = materials::at(event.material).is_none_or(|material| material.numbers().flags & DYNAMIC == 0);
    let explodes = bullet.flags & flags::EXPLOSIVE != 0 && is_static;
    if particles.is_none() && !explodes {
        return;
    }
    let place = facing(dir, event.point);
    if let Some(particles) = particles {
        if let Some(name) = particles.c_str() {
            shown::burst(name, &place, true, false);
        }
    }
    if explodes {
        let explosions = &(*bullets()).explosions;
        if let Some(name) = usize::try_from(one_of(explosions.len() as u32, random())).ok().and_then(|i| explosions.get(i)) {
            shown::burst(name, &place, true, false);
        }
    }
}

/// `DynamicObjectHit`
unsafe fn strike(event: &Event, whom: Object) {
    mark(event, Some(whom), gets_marks(whom));
    let Event { bullet, hit, force, .. } = event;
    if bullet.flags & flags::ALLOW_SENDHIT == 0 {
        return;
    }
    // On the bone, or on the object if it has none
    let bone = bones(whom).map(|bones| models::bone_now(bones, hit.element as u16).read_unaligned());
    let Force { power: usual, impulse } = *force;
    whole::send_hit(
        whom.id(),
        &Blow {
            power: power(usual, bullet.parent.into(), hit_modifier.get()),
            dir: bullet.dir,
            who_id: bullet.parent,
            weapon_id: bullet.weapon,
            bone: hit.element as u16,
            place: PackedPlace(place_on_bone(&whom.place(), bone.as_ref(), event.point)),
            impulse,
            kind: bullet.hit_type,
            armor_piercing: bullet.armor_piercing,
            add_wound: true,
            is_aimed: bullet.flags & flags::AIM_BULLET != 0,
            bullet_id: bullet.id,
            ..Blow::NONE
        },
    );
}

/// This object goes: `net_Relcase`
pub fn forget(object: RawObject) {
    if !shots().is_null() {
        // SAFETY: between frames, when nothing flies
        unsafe { (*bullets()).forget(object) };
    }
}

/// `CBulletManager::Render`
pub(crate) unsafe fn draw() {
    /// Two triangles of 3 corners, for the trace and the glow
    const CORNERS: u32 = 12;
    const TRIANGLES: u32 = 0;
    const NO_CULL: u32 = 1;
    const CULL_BACK: u32 = 3;
    let _held = PLACE.lock.hold();
    let Shots { bullets, look, .. } = &*shots();
    let count = bullets.bullets.len();
    if count == 0 {
        return;
    }
    xr_rs_pictures_start(count as u32 * CORNERS, TRIANGLES, Points::InWorld);
    let player = viewer().map(Object::id);
    let frame = now().2;
    let camera = &raw const (*data()).numbers;
    let (eye, ahead, top, right) = ((*camera).position, (*camera).direction, (*camera).top, (*camera).right);
    let has_tracers = psActorFlags.get() & AF_USE_TRACERS != 0;
    for i in 0..if has_tracers { count } else { 0 } {
        let Some(Tracer { pos, center, dir, length, width, speed, parent, color }) = bullets.tracer(i, eye, frame, g_render_short_tracers.get() != 0) else { continue };
        if !is_seen(center, length * 0.5) {
            continue;
        }
        let color = look.colors[usize::from(color)];
        let mut sheet = [Vec3::ZERO; 4];
        if player == Some(parent) {
            xr_rs_tracer_glow(&pos, &right, &top, speed, width, look.glow_size, &mut sheet);
            push(&sheet, [32.0 / 64.0, 0.0], [1.0, 32.0 / 512.0], color);
        }
        xr_rs_tracer_trace(&center, &dir, &ahead, width, length, look.length, &mut sheet);
        push(&sheet, [0.0, 1.0], [16.0 / 64.0, 0.0], color);
    }
    xr_rs_pictures_cull(NO_CULL);
    xr_rs_pictures_world(&Matrix::IDENTITY);
    xr_rs_pictures_shader(look.shader.as_ref().map_or(null_mut(), ShaderRef::address).cast());
    xr_rs_pictures_finish();
    xr_rs_pictures_cull(CULL_BACK);
}

fn is_seen(center: Vec3, radius: f32) -> bool {
    #[cfg(windows)]
    // SAFETY: the renderer has it for good.
    return unsafe { (*crate::graphics::game::view_seen()).test_sphere_dirty(center, radius) };
    #[cfg(not(windows))]
    {
        let _ = (center, radius);
        true
    }
}

unsafe fn push(sheet: &[Vec3; 4], min: [f32; 2], max: [f32; 2], color: u32) {
    let [d, a, c, b] = [(sheet[0], min[0], max[1]), (sheet[1], min[0], min[1]), (sheet[2], max[0], max[1]), (sheet[3], max[0], min[1])];
    for (p, u, v) in [d, a, c, c, a, b] {
        xr_rs_pictures_point(p.x, p.y, p.z, color, u, v);
    }
}

// ---- the level ----
//
// The safety of all of these: there is a level, and the main thread calls, but for `work`.

/// A level begins.
pub(crate) unsafe fn begin() {
    let new = Box::into_raw(Box::new(Shots::new()));
    *PLACE.it.get() = new;
}

/// It ends. Nothing flies any more.
pub(crate) unsafe fn end() {
    let old = core::mem::replace(&mut *PLACE.it.get(), null_mut());
    if !old.is_null() {
        let mut old = Box::from_raw(old);
        old.whines.drain(..).for_each(Sound::leave);
    }
}

pub(crate) unsafe fn load() {
    forget_all();
    (*shots()).read();
}

pub(crate) unsafe fn forget_all() {
    let _held = PLACE.lock.hold();
    (*bullets()).clear();
}
