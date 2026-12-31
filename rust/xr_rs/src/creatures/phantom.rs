//! Phantoms appear, fly at the player and hurt the mind of whom they reach. From `ai/phantom/phantom.cpp`.

use super::{event, put, HEARS, SEEN_BY_NPCS};
use crate::hit::Blow;
use crate::core_code::text::items;
use crate::entities::fields::{ALifeCreatureAbstractFields, VisualFields};
use crate::game_object::wants_to_go;
use crate::game_server::events::ev;
use crate::graphics::hands::{self as models, Blend, Moves};
use crate::handles::{Particles, Sound, LOOPED, ONCE};
use crate::hit::kind;
use crate::math::{angle, Matrix, Vec3};
use crate::mutants::settings::needed;
use crate::net_packet::NetPacket;
use crate::object::Object;
use crate::weather_config::Section;
use crate::whole::{is as is_whole, Deed, Me, What, Whole};
use core::cell::{Cell, RefCell};
use core::ffi::{c_void, CStr};
use core::mem::offset_of;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicI32, Ordering::Relaxed};
use std::ffi::CString;

/// `EState`
mod is {
    pub const INVALID: i32 = -2;
    pub const IDLE: i32 = -1;
    pub const BIRTH: i32 = 0;
    pub const FLY: i32 = 1;
    pub const CONTACT: i32 = 2;
    pub const SHOOT: i32 = 3;
}

/// Its states from [`is::BIRTH`] on, in the config
const NAMES: [&str; 4] = ["birth", "fly", "contact", "shoot"];

/// How it looks and sounds in a state
#[derive(Default)]
struct Look {
    particles: CString,
    sound: Option<Sound>,
    motion: u32,
}

/// `CPhantom`. The game may come back to it while it is asked for something, so all that changes then is in cells.
#[repr(C)]
pub struct Phantom {
    // The rig looks at these: oracle/rules/creatures.cpp
    // Whoever moves the bones on ends a motion, in any thread.
    state: AtomicI32,
    next_state: AtomicI32,
    heading: Cell<f32>,
    pitch: Cell<f32>,

    speed: f32,
    turn_speed: f32,
    contact_hit: f32,
    looks: [Look; 4],
    /// Those that fly with it
    fly_particles: RefCell<Option<Particles>>,
    /// If scripts have given it none, whoever is played
    enemy: Cell<Option<Object>>,
    me: Me,
}

const _: () = assert!(offset_of!(Phantom, pitch) == 12);

impl Phantom {
    fn new(me: Me) -> Phantom {
        Phantom {
            state: AtomicI32::new(is::INVALID),
            next_state: AtomicI32::new(is::INVALID),
            heading: Cell::new(0.0),
            pitch: Cell::new(0.0),
            speed: 4.0,
            turn_speed: 1.7,
            contact_hit: 0.0,
            looks: Default::default(),
            fly_particles: RefCell::new(None),
            enemy: Cell::new(None),
            me,
        }
    }

    /// `Load`
    fn load(&mut self, from: &Section) {
        self.speed = needed(from, c"speed");
        self.turn_speed = needed(from, c"angular_speed");
        self.contact_hit = needed(from, c"contact_hit");
        for (look, name) in self.looks.iter_mut().zip(NAMES) {
            let text = |what: &str| {
                let key = CString::new(format!("{what}_{name}")).unwrap();
                from.ask_text(&key, true).unwrap_or_default()
            };
            look.particles = text("particles").to_owned();
            let sound = text("sound");
            if !sound.is_empty() {
                look.sound = Some(Sound::new(sound));
            }
        }
    }

    /// `net_Spawn`: it looks at its enemy and is about to be born. SAFETY: `form` is its place.
    unsafe fn begin(&mut self, form: *mut Matrix) {
        let ahead = self.enemy().position().sub((*form).c).normalize();
        (*form).k = ahead;
        (*form).j = Vec3::new(0.0, 1.0, 0.0);
        (*form).i = (*form).j.cross(ahead);
        let (heading, pitch) = ahead.hp();
        self.heading.set(heading);
        self.pitch.set(pitch);

        let model = self.moves();
        for (look, name) in self.looks.iter_mut().zip(NAMES) {
            let name = CString::new(format!("{name}_0")).unwrap();
            look.motion = models::motion(model, name.as_ptr());
            assert!(look.motion != u32::MAX, "a phantom has no motion {name:?}");
        }
        self.next_state.store(is::BIRTH, Relaxed);
    }

    /// `net_Destroy`
    fn end(&self) {
        if let Some(sound) = &self.look(is::FLY).sound {
            sound.stop();
        }
        self.fly_particles.replace(None);
    }

    unsafe fn enemy(&self) -> Object {
        self.enemy.get().unwrap_or_else(|| {
            let played = super::played();
            self.enemy.set(Some(played));
            played
        })
    }

    unsafe fn moves(&self) -> Moves {
        models::moves(self.me.model())
    }

    /// Of a state from [`is::BIRTH`] on
    fn look(&self, state: i32) -> &Look {
        &self.looks[state as usize]
    }

    fn show_particles(&self, state: i32, once: bool, place: &Matrix) -> Particles {
        let particles = Particles::new(&self.look(state).particles, once);
        particles.move_to(place, &Vec3::ZERO);
        particles.play();
        particles
    }

    /// `SwitchToState_internal`. SAFETY: `form` is its place.
    unsafe fn change(&self, form: *const Matrix) {
        let (state, next) = (self.state.load(Relaxed), self.next_state.load(Relaxed));
        if state == next {
            return;
        }
        let (center, radius) = super::ball(self.me.object);
        let mut place = *form;
        place.c = center;

        if state == is::CONTACT || state == is::SHOOT {
            self.show_particles(state, false, &place).leave();
        }
        if state == is::CONTACT && center.distance_to_sqr(super::ball(self.enemy()).0) < radius * radius {
            self.hurt_enemy();
        }

        if next >= is::BIRTH {
            let look = self.look(next);
            let is_flying = next == is::FLY;
            if is_flying {
                *self.fly_particles.borrow_mut() = Some(self.show_particles(next, false, &place));
            } else if next != is::CONTACT {
                self.show_particles(next, true, &place).leave();
            }
            if let Some(sound) = &look.sound {
                sound.play_at(&place.c, if is_flying { LOOPED } else { ONCE });
            }
            let whom = if is_flying { null_mut() } else { (self as *const Phantom).cast_mut().cast() };
            models::play_told(self.moves(), look.motion, true, motion_ends, whom);
        } else {
            if let Some(sound) = &self.look(state).sound {
                sound.stop();
            }
            self.fly_particles.replace(None);
        }
        self.state.store(next, Relaxed);
    }

    /// `UpdateCL`. SAFETY: `form` is its place.
    unsafe fn update(&self, form: *mut Matrix, dt: f32) {
        match self.state.load(Relaxed) {
            is::IDLE => wants_to_go(self.me.object),
            state @ (is::FLY | is::CONTACT | is::SHOOT) => {
                let enemy = self.enemy();
                *form = self.fly(&*form, enemy.position(), dt);
                let (center, radius) = super::ball(self.me.object);
                self.take_along(&*form, center, enemy.position());
                if state == is::FLY && self.is_alive() {
                    let (enemy_center, enemy_radius) = super::ball(enemy);
                    let reach = radius + enemy_radius;
                    if center.distance_to_sqr(enemy_center) < reach * reach {
                        self.next_state.store(is::CONTACT, Relaxed);
                        self.die();
                    }
                }
            }
            _ => {}
        }
        self.change(form);
    }

    /// `UpdatePosition`: it flies at its enemy.
    fn fly(&self, form: &Matrix, enemy: Vec3, dt: f32) -> Matrix {
        let position = form.c;
        let (mut heading, mut pitch) = (self.heading.get(), self.pitch.get());
        let (to_heading, to_pitch) = enemy.sub(position).hp();
        angle::turn(&mut heading, to_heading, self.turn_speed, dt);
        angle::turn(&mut pitch, to_pitch, self.turn_speed, dt);
        self.heading.set(heading);
        self.pitch.set(pitch);
        let mut form = Matrix::rotate_y(-heading);
        form.c = position.mad(Vec3::from_hp(heading, pitch), self.speed * dt);
        form
    }

    /// `UpdateFlyMedia`: its particles and its sound go with it.
    fn take_along(&self, form: &Matrix, center: Vec3, enemy: Vec3) {
        if let Some(particles) = &*self.fly_particles.borrow() {
            let speed = enemy.sub(form.c).normalize_safe().mul(self.speed);
            particles.move_to(&Matrix { c: center, ..*form }, &speed);
        }
        if let Some(sound) = self.look(is::FLY).sound.as_ref().filter(|sound| sound.plays()) {
            sound.move_to(&center);
        }
    }

    /// `animation_end_callback`: the motion of its state is over.
    /// `SetEnemy`
    pub(crate) fn haunts(&self, whom: Object) {
        self.enemy.set(Some(whom));
    }

    fn end_motion(&self) {
        match self.state.load(Relaxed) {
            is::BIRTH => self.next_state.store(is::FLY, Relaxed),
            is::CONTACT | is::SHOOT => self.next_state.store(is::IDLE, Relaxed),
            _ => {}
        }
    }

    unsafe fn is_alive(&self) -> bool {
        super::health(self.me.object) > 0.0
    }

    /// `PsyHit`: a telepathic hit for its enemy
    unsafe fn hurt_enemy(&self) {
        let id = self.me.object.id();
        let mut packet = event(ev::HIT, self.enemy().id());
        put(packet.w_u16(id).and_then(|()| packet.w_u16(id)));
        put(packet.w_dir([0.0, 1.0, 0.0]));
        put(packet.w_float(self.contact_hit));
        put(packet.w_u16(super::NO_BONE));
        put(packet.w_vec3([0.0; 3]));
        put(packet.w_float(0.0));
        put(packet.w_u16(0)); // not aimed
        put(packet.w_u16(kind::TELEPATIC as u16));
        put(packet.w_u32(u32::MAX)); // no bullet
        super::send(packet);
    }

    /// It hits itself, hard enough for anything.
    unsafe fn die(&self) {
        let mut hit = Blow {
            power: 1000.0,
            dir: Vec3::new(0.0, 0.0, 1.0),
            who: Some(self.me.object),
            who_id: self.me.object.id(),
            impulse: 100.0,
            kind: kind::FIRE_WOUND,
            add_wound: true,
            ..Blow::NONE
        };
        self.take_hit();
        if self.is_alive() {
            self.me.usual(Deed::hit_with(&mut hit));
        }
    }

    /// `Hit`
    fn take_hit(&self) {
        if matches!(self.next_state.load(Relaxed), is::FLY | is::BIRTH) {
            self.next_state.store(is::SHOOT, Relaxed);
        }
    }
}

impl Drop for Phantom {
    /// What it says last is heard to its end.
    fn drop(&mut self) {
        for look in &mut self.looks {
            if let Some(sound) = look.sound.take() {
                sound.leave();
            }
        }
    }
}

/// The motion of its state is over. SAFETY: whom it tells is null, or the phantom whose model this is.
unsafe extern "C-unwind" fn motion_ends(blend: *mut Blend) {
    if let Some(phantom) = (*blend).callback_param.cast::<Phantom>().as_ref() {
        phantom.end_motion();
    }
}

/// `SetEnemy`: a script says whom it haunts.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_phantom_haunt(phantom: *const c_void, whom: Option<Object>) {
    (*phantom.cast::<Phantom>()).enemy.set(whom)
}

impl Whole for Phantom {
    const IS: u32 = is_whole::WITHOUT_CELLS;

    const WANTS: u32 = What::Reads.bit();

    unsafe fn new(me: Me) -> Phantom {
        Phantom::new(me)
    }

    unsafe fn does(it: *mut Phantom, deed: Deed) -> bool {
        let me = (*it).me;
        let object = me.object;
        match deed.what {
            What::Reads => {
                me.usual(deed);
                object.set_in_tree(SEEN_BY_NPCS | HEARS, false);
                me.with_section_of_game(deed.text(), |section| (*it).load(section));
            }
            What::Comes => {
                take_a_look(me, deed);
                if !me.usual(deed) {
                    return false;
                }
                (*it).enemy.set(Some(super::played()));
                super::set_health(object, 0.001);
                let form = &raw mut (*object.form()).place;
                (*it).begin(form);
                (*it).change(form);
                me.show(true, true);
            }
            What::Goes => {
                me.usual(deed);
                (*it).end();
            }
            What::Think => {
                object.set_in_tree(SEEN_BY_NPCS, false);
                me.usual(deed);
                models::go_on((*it).moves());
            }
            What::Frame => {
                me.usual(deed);
                (*it).update(&raw mut (*object.form()).place, me.now().1);
            }
            What::Hit => {
                (*it).take_hit();
                if (*it).is_alive() {
                    me.usual(deed);
                }
            }
            What::Exports => send(object, deed.packet()),
            What::Save | What::Load => {} // a saved game knows nothing of phantoms
            _ => return me.usual(deed),
        }
        true
    }
}

/// `net_Spawn`: one of its models, if the server has not chosen one
unsafe fn take_a_look(me: Me, deed: Deed) {
    let record = me.record(deed);
    let look = record.of::<VisualFields>();
    if look.visual_name.c_str().is_none_or(CStr::is_empty) {
        me.with_section(|section| {
            let names = items(section.ask_text(c"visuals", true).unwrap_or_default(), b',');
            let name = names[super::random().rand_i_range(0, names.len() as i32) as usize].trim_ascii();
            let name = CString::new(name).unwrap();
            look.set(&name);
            let mut packet = event(ev::CHANGE_VISUAL, (*record.address()).id);
            put(packet.w_string_z(name.as_bytes()));
            super::send(packet);
        });
    }
    // Alundaio: or phantoms of scripts crash
    record.of::<ALifeCreatureAbstractFields>().killer_id = u16::MAX;
}

/// `net_Export`
unsafe fn send(object: Object, packet: &mut NetPacket) {
    put(packet.w_float(super::health(object)));
    put(packet.w_float(0.0));
    put(packet.w_u32(0));
    put(packet.w_u32(0));
    put(packet.w_u32(super::time()));
    put(packet.w_u8(0));
    let (yaw, pitch, _) = object.place().hpb();
    for angle in [yaw, yaw, pitch, 0.0] {
        put(packet.w_float(angle));
    }
    super::put_group(object, packet);
}
