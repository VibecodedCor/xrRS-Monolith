//! Lists that scripts ask for (animations of lights, levels, marks on the map), and calls that leave a part of what they want
//! open or bring it in a table (`level.add_cam_effector`, `level.set_cam_custom_position_direction`, `level.add_bullet`).

use super::bind::offer::{free, offer_in, Answer, Any, Argument, ByValue, Choice, Nothing, Out, Text, With};
use super::lua::{lua, State, NUMBER, STRING, TABLE};
use crate::alife::templates::level_names;
use crate::bullet::Force;
use crate::bullet_list::{cartridge, Shot};
use crate::camera_lists::{self, CameraWork};
use crate::items::carried::Cartridge;
use crate::items::magazine::Numbers;
use crate::math::Vec3;
use crate::view_effects::ffi::CameraMotion;
use crate::weather_config::Section;
use crate::{materials, shots, things};
use super::engine::engine;
use super::on_level::{self, NO_PLAYER};
use super::owners::Try;
use super::surroundings::say;
use core::ffi::{c_int, CStr};
use core::ptr::null;

/// It is on the stack already.
pub(crate) struct Here;

impl Answer for Here {
    unsafe fn give(self, _: *mut State) -> c_int {
        1
    }
}

// ---- lists ----

/// A list that is at the top of the stack. There is nothing in it that would have to be dropped if Lua runs out of memory.
pub(super) struct List {
    l: *mut State,
    count: c_int,
}

impl List {
    pub(super) unsafe fn new(l: *mut State) -> List {
        (lua().createtable)(l, 0, 0);
        List { l, count: 0 }
    }

    pub(super) unsafe fn add(&mut self, what: impl Answer) {
        what.give(self.l);
        self.count += 1;
        (lua().rawseti)(self.l, -2, self.count);
    }
}

unsafe fn list_lanims(l: *mut State) -> Here {
    let mut list = List::new(l);
    for i in 0.. {
        let Some(animation) = crate::light_anim::xr_rs_lanims_at(i).as_ref() else { break };
        list.add(Text(crate::light_anim::xr_rs_lanim_name(animation)));
    }
    Here
}

unsafe fn list_levels(l: *mut State) -> Here {
    let mut list = List::new(l);
    level_names().iter().for_each(|name| list.add(Text(name.as_ptr())));
    Here
}

/// A table with names
pub(crate) struct Named<'a, T>(pub(crate) &'a [(&'static [u8], T)]);

impl<T: Answer + Copy> Answer for Named<'_, T> {
    unsafe fn give(self, l: *mut State) -> c_int {
        (lua().createtable)(l, 0, 0);
        self.fill(l);
        1
    }
}

impl<T: Answer + Copy> Named<'_, T> {
    pub(crate) unsafe fn fill(&self, l: *mut State) {
        for (name, what) in self.0 {
            lua().push(l, name);
            what.give(l);
            (lua().rawset)(l, -3);
        }
    }
}

// ---- the camera ----

/// Gives back how long it takes. 0 for a number leaves it as it is.
unsafe fn cam_effect(file: Text, number: i32, cyclic: bool, then: Text, fov: f32, hands: Option<bool>, power: f32, speed: f32) -> Try<f32> {
    let cameras = camera_lists::of_player().ok_or(NO_PLAYER)?;
    let (life, does) = CameraMotion::of_script(file.0, then.0, cyclic, fov, power, speed).open();
    cameras.add_camera(CameraWork::new(number, life, does).with_hands(hands.unwrap_or(true)));
    Ok(life)
}

unsafe fn cam_place(at: Out<Vec3>, turn: Out<Vec3>, smoothing: u32, shows_hands: bool, moves_hands: bool) -> Try<Nothing> {
    // As a number with a sign
    let smoothing = (smoothing as i32).max(1) as u32;
    on_level::follow(*at.0, *turn.0, smoothing, shows_hands, moves_hands)
}

// ---- a bullet ----

struct Bullet {
    ammo: Text,
    at: Vec3,
    way: Vec3,
    speed: f32,
    power: f32,
    impulse: f32,
    range: f32,
    air: f32,
    kind: i32,
    sender: u16,
    weapon: u16,
}

/// It leaves at once, from nobody's weapon.
unsafe fn fire(b: &Bullet) {
    let name = CStr::from_ptr(b.ammo.0);
    let lines = things::settings().lines();
    let mut round = Cartridge { numbers: Numbers::NEW, flags: cartridge::TRACER | cartridge::RICOCHET, one_tracer_in_five: false, material: null(), short_name: null() };
    round.read(&Section::new(&lines, name), 1.0);
    // The name of the section as the configs keep it, for as long as the bullet flies
    let Some(section) = things::settings().section(name.to_bytes()) else { return };
    let material = if round.material.is_null() { b"objects\\bullet" } else { CStr::from_ptr(round.material).to_bytes() };
    let material = materials::index_of_name(material);
    shots::shoot(&mut Shot {
        pos: b.at,
        dir: b.way,
        speed: b.speed,
        force: Force { power: b.power, impulse: b.impulse },
        distance: b.range,
        air_resistance: b.air,
        hit_type: b.kind as u32,
        number: 0,
        id: 0,
        frame: 0,
        time: 0,
        parent: b.sender,
        weapon: b.weapon,
        material,
        cartridge_flags: round.flags,
        one_tracer_in_five: round.one_tracer_in_five,
        sends_hit: true,
        aimed: false,
        is_silenced: false,
        shows_silenced: false,
        section: section.name.c_text(),
        numbers: &round.numbers,
    });
}

/// `name` of the table. What is missing or no number counts as 0 where a number is wanted.
unsafe fn part<T: Argument>(table: Any, name: &'static CStr) -> T {
    let (l, lua) = (table.l, lua());
    lua.push(l, name.to_bytes());
    (lua.gettable)(l, table.at);
    let what = T::get(l, -1);
    lua.pop(l, 1);
    what
}

/// The same for what is no number: without it there is no bullet.
unsafe fn needed<T: Argument>(table: Any, name: &'static CStr, good: impl Fn(*mut State) -> bool) -> Result<T, Vec<u8>> {
    let (l, lua) = (table.l, lua());
    lua.push(l, name.to_bytes());
    (lua.gettable)(l, table.at);
    if !good(l) {
        return Err([b"add_bullet: wrong or missing ", name.to_bytes()].concat());
    }
    let what = T::get(l, -1);
    lua.pop(l, 1);
    Ok(what)
}

unsafe fn shoot(table: Any) -> Result<Nothing, Vec<u8>> {
    if (lua().kind)(table.l, table.at) != TABLE {
        say(&[b"!AddBullet(::luabind::object t): argument is not a table"]);
        engine().print_stack();
        return Ok(Nothing);
    }
    let is_vector = |l| ByValue::<Vec3>::fits(l, -1) >= 0;
    let sender = part(table, c"sender");
    // Whose weapon it is, if a mod says so
    let weapon = Some(part(table, c"senderweapon")).filter(|weapon| *weapon != 0).unwrap_or(sender);
    let bullet = Bullet {
        at: needed::<ByValue<Vec3>>(table, c"pos", is_vector)?.0,
        way: needed::<ByValue<Vec3>>(table, c"dir", is_vector)?.0,
        speed: part(table, c"speed"),
        power: part(table, c"power"),
        impulse: part(table, c"impulse"),
        range: part(table, c"max_dist"),
        air: part(table, c"air_resistance"),
        kind: part::<Choice>(table, c"hit_type").0,
        sender,
        weapon,
        // The text stays in the table, or is of a number and goes at the next chance: it is read last.
        ammo: needed(table, c"ammo_sect", |l| matches!((lua().kind)(l, -1), STRING | NUMBER))?,
    };
    fire(&bullet);
    Ok(Nothing)
}

/// # Safety
/// Lua is there.
pub(super) unsafe fn offer(l: *mut State) {
    offer_in(l, c"game", &[
        (c"list_lanims", free(|| With(|l| unsafe { list_lanims(l) }))),
        (c"level_names", free(|| With(|l| unsafe { list_levels(l) }))),
    ]);
    type V = Out<Vec3>;
    offer_in(l, c"level", &[
        (c"set_cam_custom_position_direction", free(|at: V, turn: V, smoothing: u32, shows: bool, moves: bool| unsafe {
            cam_place(at, turn, smoothing, shows, moves)
        })),
        (c"set_cam_custom_position_direction", free(|at: V, turn: V, smoothing: u32, shows: bool| unsafe { cam_place(at, turn, smoothing, shows, false) })),
        (c"set_cam_custom_position_direction", free(|at: V, turn: V, smoothing: u32| unsafe { cam_place(at, turn, smoothing, false, false) })),
        (c"set_cam_custom_position_direction", free(|at: V, turn: V| unsafe { cam_place(at, turn, 1, false, false) })),
        (c"add_cam_effector", free(|file: Text, number: i32, cyclic: bool, then: Text| unsafe {
            cam_effect(file, number, cyclic, then, 0.0, None, 0.0, 0.0)
        })),
        (c"add_cam_effector", free(|file: Text, number: i32, cyclic: bool, then: Text, fov: f32| unsafe {
            cam_effect(file, number, cyclic, then, fov, None, 0.0, 0.0)
        })),
        (c"add_cam_effector", free(|file: Text, number: i32, cyclic: bool, then: Text, fov: f32, hands: bool| unsafe {
            cam_effect(file, number, cyclic, then, fov, Some(hands), 0.0, 0.0)
        })),
        (c"add_cam_effector", free(|file: Text, number: i32, cyclic: bool, then: Text, fov: f32, hands: bool, power: f32| unsafe {
            cam_effect(file, number, cyclic, then, fov, Some(hands), power, 0.0)
        })),
        (c"add_cam_effector", free(|file: Text, number: i32, cyclic: bool, then: Text, fov: f32, hands: bool, power: f32, speed: f32| unsafe {
            cam_effect(file, number, cyclic, then, fov, Some(hands), power, speed)
        })),
        (c"add_bullet", free(|at: ByValue<Vec3>, way: ByValue<Vec3>, speed: f32, power: f32, impulse: f32, sender: u16, kind: Choice, range: f32, ammo: Text,
            air: f32| unsafe {
            fire(&Bullet { ammo, at: at.0, way: way.0, speed, power, impulse, range, air, kind: kind.0, sender, weapon: sender });
            Nothing
        })),
        (c"add_bullet", free(|table: Any| unsafe { shoot(table) })),
    ]);
}
