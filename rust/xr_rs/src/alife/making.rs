//! How A-Life makes objects, what it gives them, and how somebody dies while he is offline: from `alife_simulator_base`,
//! `alife_object` and `alife_trader_abstract`. How they are registered and released is in [`super::coming`], and which ones a new game
//! begins with in [`super::spawns`].
//!
//! The rules work on the objects' own fields. Whatever a script may take part in is asked for ([`Ask`]), in the order of the C++.

use super::game::maker;
use super::host::{Result, Thrown};
use crate::configs::{Config, Sect, SharedStr};
use crate::core_code::text;
use crate::entities::fields::*;
use crate::entities::kinds::Kind;
use crate::math::random::{Random, Shared};
use crate::math::{scalar, Vec3, EPS_S};
use crate::navigation::game_graph::Vertex;
use crate::num;
use crate::server_entity::SPAWN_VERSION;
use core::ffi::{c_char, c_void, CStr};
use core::ptr;

/// What only the game can do. What goes with it is in brackets.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    /// (name of a section) A new object, by itself. The game ends if there is no such thing.
    Make,
    /// A number that is free
    NewId,
    /// (another object) It becomes as that one, by way of a packet.
    CopyFrom,
    /// It has to be somewhere if it needs a place.
    CheckVertex,
    /// The section of those that this group is made of
    MemberSection,
    Register,
    /// It gets what it brings along. The game comes back here for that.
    Supply,
    TellSpawned,
    CanSave,
    AssignToGraph,
    /// The object that has it
    Parent,
    /// (his PDA) A trader or human becomes somebody, and so does the PDA.
    ChooseCharacter,
    /// The config that the object has for itself
    OwnConfig,
    /// The config of what his character brings along, null if it brings nothing
    CharacterSupplies,
    /// The name of the level where it is
    LevelName,
    // ---- dying ----
    /// (a place of the game graph, `u16`) One of the points to die at, a [`Point`]
    DeathPoint,
    Unschedule,
    /// (the place where he was, `u16`)
    MoveInGraph,
}

/// `XrRsMaker`
#[repr(C)]
pub struct Maker {
    pub(super) ctx: *mut c_void,
    /// False: something was thrown.
    pub(super) ask:
        unsafe extern "C" fn(ctx: *mut c_void, what: Ask, object: *mut AbstractFields, with: *const c_void, answer: *mut *mut c_void) -> bool,
    pub(super) settings: *const Config,
    /// `::Random`
    pub(super) random: *const Shared,
}

/// Where something new is: `XrRsMakerPlace`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Place {
    pub position: Vec3,
    pub vertex: u32,
    pub graph: u16,
}

/// `GameGraph::CLevelPoint`
#[repr(C)]
pub(super) struct Point {
    position: Vec3,
    vertex: u32,
    distance: f32,
}

impl Point {
    /// Where the vertex itself is, for one that has no points to die at
    pub(super) fn of(vertex: &Vertex) -> Point {
        Point { position: vertex.level_point, vertex: vertex.level_vertex_id(), distance: 0.0 }
    }
}

const NOBODY: u16 = u16::MAX;
const NO_PHANTOM: u16 = u16::MAX;
const NO_TEMPLATE: u16 = u16::MAX;

/// `ALife::eAddonAttachable`
const ATTACHABLE: u32 = 2;

/// `CSE_ALifeItemWeapon::EWeaponAddonState`
mod addon {
    pub const SCOPE: u8 = 1;
    pub const LAUNCHER: u8 = 2;
    pub const SILENCER: u8 = 4;
}

fn place_of(e: Entity) -> Place {
    let object = e.of::<ALifeObjectFields>();
    Place { position: e.of::<AbstractFields>().position, vertex: object.node_id, graph: object.graph_id }
}

/// Its section, and its number with four digits at least
fn name_after_section(e: Entity) {
    let all = e.of::<AbstractFields>();
    let mut name = all.name.text().to_vec();
    name.extend(format!("{:04}\0", all.id).bytes());
    set_own_text(&mut all.name_replace, name.as_ptr().cast());
}

impl Maker {
    fn ask(&self, what: Ask, e: Entity, with: *const c_void) -> Result<*mut c_void> {
        self.call(what, e.address(), with)
    }

    fn call(&self, what: Ask, object: *mut AbstractFields, with: *const c_void) -> Result<*mut c_void> {
        let mut answer = ptr::null_mut();
        // SAFETY: C++ makes a maker for one call, and the objects exist.
        unsafe { (self.ask)(self.ctx, what, object, with, &mut answer) }.then_some(answer).ok_or(Thrown)
    }

    fn act(&self, what: Ask, e: Entity) -> Result<()> {
        self.ask(what, e, ptr::null()).map(|_| ())
    }

    fn config(&self, what: Ask, e: Entity) -> Result<Option<&Config>> {
        // SAFETY: the config stays until the maker goes.
        Ok(unsafe { self.ask(what, e, ptr::null())?.cast::<Config>().as_ref() })
    }

    fn settings(&self, section: &[u8]) -> Option<&Sect> {
        // SAFETY: the game's settings stay.
        unsafe { (*self.settings).section(section) }
    }

    fn make(&self, section: *const c_char) -> Result<Entity<'_>> {
        let made = self.call(Ask::Make, ptr::null_mut(), section.cast())?;
        // SAFETY: C++ has just made it.
        Ok(unsafe { Entity::new(made.cast()) })
    }

    fn new_id(&self, e: Entity) -> Result<()> {
        e.of::<AbstractFields>().id = self.ask(Ask::NewId, e, ptr::null())? as usize as u16;
        Ok(())
    }

    /// `spawn_item`
    fn item(&self, section: *const c_char, place: Place, parent: u16, is_registered: bool) -> Result<Entity<'_>> {
        let e = self.make(section)?;
        let all = e.of::<AbstractFields>();
        set_text(&mut all.name, section);
        all.rp = 0xff;
        all.id_parent = parent;
        all.id_phantom = NO_PHANTOM;
        all.position = place.position;
        all.version = SPAWN_VERSION;
        self.new_id(e)?;
        name_after_section(e);
        if e.is(Kind::ALifeItemWeapon) {
            let lines = self.settings(e.of::<AbstractFields>().name.text());
            let size = lines.and_then(|lines| lines.line(b"ammo_mag_size"));
            e.of::<ALifeItemWeaponFields>().ammo_elapsed = size.map_or(0, |size| num::atoi(size.second.text()) as u16);
        }
        let object = e.of::<ALifeObjectFields>();
        object.node_id = place.vertex;
        object.graph_id = place.graph;
        e.of::<AbstractFields>().spawn_id = NO_TEMPLATE;
        if is_registered {
            self.act(Ask::Register, e)?;
        }
        self.act(Ask::Supply, e)?;
        self.act(Ask::TellSpawned, e)?;
        Ok(e)
    }

    /// One of a group. All are like the template of the group.
    fn member(&self, group: Entity, template: Entity) -> Result<u16> {
        let section = self.ask(Ask::MemberSection, group, ptr::null())? as *const c_char;
        let e = self.make(section)?;
        self.ask(Ask::CopyFrom, e, template.address().cast())?;
        let all = e.of::<AbstractFields>();
        set_text(&mut all.name, section);
        all.spawn_id = template.of::<AbstractFields>().spawn_id;
        self.new_id(e)?;
        e.of::<ALifeObjectFields>().direct_control = false;
        e.of::<AbstractFields>().alife_control = true;
        name_after_section(e);
        self.act(Ask::Register, e)?;
        self.act(Ask::Supply, e)?;
        self.act(Ask::TellSpawned, e)?;
        Ok(e.of::<AbstractFields>().id)
    }

    /// Something that a new game begins with, or that comes later from the same file
    fn from_template(&self, template: Entity, number: u16, has_actor: bool) -> Result<Entity<'_>> {
        let e = self.make(template.of::<AbstractFields>().name.c_text())?;
        self.ask(Ask::CopyFrom, e, template.address().cast())?;
        self.act(Ask::CheckVertex, e)?;
        e.of::<AbstractFields>().spawn_id = number;
        if !has_actor && e.is(Kind::ALifeCreatureActor) {
            e.of::<AbstractFields>().id = 0;
        } else {
            self.new_id(e)?;
        }
        self.act(Ask::Register, e)?;
        e.of::<AbstractFields>().alife_control = true;
        if e.is(Kind::ALifeMonsterAbstract) {
            self.act(Ask::AssignToGraph, e)?;
        }
        if e.is(Kind::ALifeGroupAbstract) {
            let group = e.of::<ALifeGroupAbstractFields>();
            group.members.resize(group.count as usize);
            for at in 0..group.count as usize {
                let id = self.member(e, template)?;
                e.of::<ALifeGroupAbstractFields>().members.all_mut()[at] = id;
            }
        } else {
            self.act(Ask::Supply, e)?;
        }
        self.act(Ask::TellSpawned, e)?;
        Ok(e)
    }

    /// Something was made while the level runs, and A-Life gets to know it.
    fn made_online(&self, e: Entity) -> Result<()> {
        if !e.is(Kind::ALifeDynamicObject) {
            return Ok(());
        }
        if self.ask(Ask::CanSave, e, ptr::null())?.is_null() {
            e.of::<AbstractFields>().alife_control = false;
            return Ok(());
        }
        let parent = e.of::<AbstractFields>().id_parent;
        if parent == NOBODY {
            return self.act(Ask::Register, e);
        }
        // registered as if it lay where he stands who carries it
        // SAFETY: whoever has it is known.
        let place = place_of(unsafe { Entity::new(self.ask(Ask::Parent, e, ptr::null())?.cast()) });
        let (all, object) = (e.of::<AbstractFields>(), e.of::<ALifeObjectFields>());
        object.graph_id = place.graph;
        all.position = place.position;
        object.node_id = place.vertex;
        all.id_parent = NOBODY;
        self.act(Ask::Register, e)?;
        e.of::<AbstractFields>().id_parent = parent;
        Ok(())
    }

    // ---- what they bring along ----

    /// A PDA, and what the character that was chosen for him brings along, unless his own config says that he gets nothing
    fn trader_supplies(&self, e: Entity, own: *mut Random) -> Result<()> {
        let id = e.of::<AbstractFields>().id;
        let pda = self.item(c"device_pda".as_ptr(), place_of(e), id, true)?;
        assert!(pda.is(Kind::ALifeItemPDA), "device_pda is no PDA");
        pda.of::<ALifeItemPDAFields>().original_owner = e.of::<AbstractFields>().id;
        self.ask(Ask::ChooseCharacter, e, pda.address().cast())?;
        if e.of::<ALifeTraderAbstractFields>().specific_character.text().is_empty() {
            return Ok(());
        }
        if !e.of::<AbstractFields>().ini_string.text().is_empty() {
            let config = self.config(Ask::OwnConfig, e)?;
            if config.is_some_and(|config| config.section(b"dont_spawn_character_supplies").is_some()) {
                return Ok(());
            }
        }
        match self.config(Ask::CharacterSupplies, e)? {
            Some(from) => self.supplies(e, from, own),
            None => Ok(()),
        }
    }

    /// One line of each `[spawn_loadout]`, `[spawn_loadout2]` and so on, and all of `[spawn]`. `own`: the object's own random numbers
    fn supplies(&self, e: Entity, from: &Config, own: *mut Random) -> Result<()> {
        let mut name = b"spawn_loadout".to_vec();
        for next in 2_u32.. {
            let Some(&loadout) = from.section(&name) else { break };
            self.loadout(e, &loadout)?;
            name = format!("spawn_loadout{}", next as u8).into_bytes();
        }
        let Some(&list) = from.section(b"spawn") else { return Ok(()) };
        for thing in list.lines() {
            if self.settings(thing.first.text()).is_none() {
                continue;
            }
            let line = Line::read(thing.second.text(), b"");
            for _ in 0..line.count {
                // SAFETY: they are in the object. Scripts may draw from them too in between.
                if unsafe { (*own).rand_f_max(1.0) } < line.chance {
                    self.thing(e, thing.first, &line, false)?;
                }
            }
        }
        Ok(())
    }

    fn loadout(&self, e: Entity, loadout: &Sect) -> Result<()> {
        // SAFETY: a name of a level
        let level = unsafe { CStr::from_ptr(self.ask(Ask::LevelName, e, ptr::null())? as *const c_char) }.to_bytes();
        let lines = loadout.lines().iter().map(|thing| (thing.first, Line::read(thing.second.text(), level)));
        let fit: Vec<(SharedStr, Line)> = lines.filter(|(_, line)| !line.elsewhere).collect();
        if fit.is_empty() {
            return Ok(());
        }
        // The engine leaves out the end, so the last one is never chosen if there is another.
        // SAFETY: the engine's random numbers stay.
        let chosen = unsafe { (*self.random).rand_i_range(0, fit.len() as i32 - 1) };
        let (section, line) = &fit[chosen as usize];
        if self.settings(section.text()).is_some() {
            self.thing(e, *section, line, true)?;
        }
        Ok(())
    }

    fn thing(&self, e: Entity, section: SharedStr, line: &Line, with_ammo: bool) -> Result<()> {
        let made = self.item(section.c_text(), place_of(e), e.of::<AbstractFields>().id, true)?;
        if made.is(Kind::ALifeItemWeapon) {
            let weapon = made.of::<ALifeItemWeaponFields>();
            for (status, which) in
                [(weapon.scope_status, addon::SCOPE), (weapon.silencer_status, addon::SILENCER), (weapon.grenade_launcher_status, addon::LAUNCHER)]
            {
                if status == ATTACHABLE {
                    weapon.addon_flags = weapon.addon_flags & !which | line.addons & which;
                }
            }
            if with_ammo {
                self.ammo(e, section, line)?;
            }
        }
        if made.is(Kind::ALifeInventoryItem) {
            made.of::<ALifeInventoryItemFields>().condition = line.condition;
        }
        Ok(())
    }

    /// Boxes of the kind of ammo that the line says, or of the last kind if there are not so many
    fn ammo(&self, e: Entity, weapon: SharedStr, line: &Line) -> Result<()> {
        let kinds = self.settings(weapon.text()).and_then(|lines| lines.line(b"ammo_class"));
        let Some(section) = kinds.and_then(|kinds| kind_of_ammo(kinds.second.c_text(), line.ammo as u32)) else { return Ok(()) };
        if self.settings(&section[..section.len() - 1]).is_none() {
            return Ok(());
        }
        for _ in 0..line.count {
            self.item(section.as_ptr().cast(), place_of(e), e.of::<AbstractFields>().id, true)?;
        }
        Ok(())
    }

    // ---- dying ----

    /// Somebody dies while he is offline, at a place of the game graph.
    fn kill(&self, e: Entity, place: u16) -> Result<()> {
        let was = e.of::<ALifeObjectFields>().graph_id;
        e.of::<ALifeCreatureAbstractFields>().health = 0.0;
        let point = self.ask(Ask::DeathPoint, e, ptr::from_ref(&place).cast())?.cast::<Point>();
        // SAFETY: a point of the game graph
        let point = unsafe { &*point };
        let object = e.of::<ALifeObjectFields>();
        object.graph_id = place;
        e.of::<AbstractFields>().position = point.position;
        object.node_id = point.vertex;
        object.distance = point.distance;
        let movement = e.of::<MovementFields>();
        movement.next_graph_id = place;
        movement.prev_graph_id = place;
        self.act(Ask::Unschedule, e)?;
        if place != was {
            self.ask(Ask::MoveInGraph, e, ptr::from_ref(&was).cast())?;
        }
        Ok(())
    }
}

/// The longest section of a kind of ammo, `string128`
const LONGEST_AMMO: usize = 127;

/// The one with this number, or the last one, with a zero behind it. None if it is empty.
fn kind_of_ammo(kinds: *const c_char, number: u32) -> Option<Vec<u8>> {
    let kinds = kinds.cast::<u8>();
    // SAFETY: null, or a text of the settings
    let kind = unsafe {
        let last = text::count(kinds, b',').checked_sub(1)?;
        let from = text::from_item(kinds, number.min(last), b',')?;
        core::slice::from_raw_parts(from, text::item_len(from, b',').min(LONGEST_AMMO))
    };
    let first = kind.iter().position(|&c| !text::is_space(c))?;
    let last = kind.iter().rposition(|&c| !text::is_space(c))?;
    Some([&kind[first..=last], b"\0"].concat())
}

/// What a line says about how many of a thing there are, or how much ammo comes with it:
/// `3, cond=0.5, prob=0.2, scope, silencer, launcher, ammo_type=1, level=l01_escape`
#[derive(Clone, Copy, PartialEq, Debug)]
struct Line {
    count: u32,
    condition: f32,
    chance: f32,
    ammo: i32,
    /// See [`addon`].
    addons: u8,
    /// It is for another level.
    elsewhere: bool,
}

impl Line {
    fn read(text: &[u8], level: &[u8]) -> Line {
        let mut line = Line { count: 1, condition: 1.0, chance: 1.0, ammo: 0, addons: 0, elsewhere: false };
        if text.is_empty() {
            return line;
        }
        let has = |what: &[u8]| after(text, what).is_some();
        line.elsewhere = has(b"level=") && !has(level);

        let first = text.split(|&c| c == b',').next().unwrap_or_default();
        line.count = match num::atoi(&first[..first.len().min(COUNT_SIZE)]) {
            0 => 1,
            count => count as u32,
        };
        if let Some(chance) = after(text, b"prob=") {
            line.chance = num::atof(chance) as f32;
        }
        if scalar::is_zero(line.chance, EPS_S) {
            line.chance = 1.0;
        }
        if let Some(condition) = after(text, b"cond=") {
            line.condition = num::atof(condition) as f32;
        }
        if let Some(ammo) = after(text, b"ammo_type=") {
            line.ammo = num::atoi(ammo);
        }
        for (name, which) in [(&b"scope"[..], addon::SCOPE), (b"silencer", addon::SILENCER), (b"launcher", addon::LAUNCHER)] {
            if has(name) {
                line.addons |= which;
            }
        }
        line
    }
}

/// The engine copies the count into a buffer of 64.
const COUNT_SIZE: usize = 63;

/// What comes after the first `what` in `text`
fn after<'a>(text: &'a [u8], what: &[u8]) -> Option<&'a [u8]> {
    (0..=text.len()).map(|i| &text[i..]).find_map(|rest| rest.strip_prefix(what))
}

// ---- for the objects of the game's own world ----

fn done<T>(made: Result<T>) -> T {
    made.unwrap_or_else(|_| unreachable!("nothing is thrown in Rust"))
}

/// Something new, by the name of its section
///
/// # Safety
/// There is a world, and scripts run. That goes for these functions.
pub unsafe fn item<'a>(section: *const c_char, place: Place, parent: u16, is_registered: bool) -> Entity<'a> {
    Entity::new(done(maker().item(section, place, parent, is_registered)).address())
}

/// What an object brings along by a config
pub unsafe fn supplies(e: Entity, from: &Config) {
    done(maker().supplies(e, from, e.random()));
}

/// What comes with his character
pub unsafe fn trader_supplies(e: Entity) {
    done(maker().trader_supplies(e, e.random()));
}

// ---- for game.rs, and for the test rigs of before ----

/// # Safety
/// `section` is a text. That and the objects live as long as this goes on. That goes for all functions here.
pub(crate) unsafe fn xr_rs_make_item(maker: &Maker, section: *const c_char, place: &Place, parent: u16, is_registered: bool) -> *mut AbstractFields {
    maker.item(section, *place, parent, is_registered).map_or(ptr::null_mut(), |e| e.address())
}

/// # Safety
/// See above.
pub(crate) unsafe fn xr_rs_make_from_template(maker: &Maker, template: *mut AbstractFields, number: u16, has_actor: bool) -> *mut AbstractFields {
    maker.from_template(unsafe { Entity::new(template) }, number, has_actor).map_or(ptr::null_mut(), |e| e.address())
}

/// # Safety
/// See above.
pub(crate) unsafe fn xr_rs_make_known(maker: &Maker, object: *mut AbstractFields) {
    let _ = maker.made_online(unsafe { Entity::new(object) });
}

/// # Safety
/// See above.
pub(crate) unsafe fn xr_rs_make_dead(maker: &Maker, monster: *mut AbstractFields, place: u16) {
    let _ = maker.kill(unsafe { Entity::new(monster) }, place);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_say_what_comes_along() {
        let line = Line::read(b" 3, cond=0.5, scope, ammo_type=1, level=l01_escape", b"l01_escape");
        assert_eq!(line, Line { count: 3, condition: 0.5, chance: 1.0, ammo: 1, addons: addon::SCOPE, elsewhere: false });
        assert_eq!(Line::read(b"prob=0, level=l02", b"l01"), Line { count: 1, condition: 1.0, chance: 1.0, ammo: 0, addons: 0, elsewhere: true });
        assert_eq!(Line::read(b"", b"").count, 1);
    }

    #[test]
    fn a_vertex_is_a_place_to_die_at() {
        let place = Vec3 { x: 1.0, y: 2.0, z: 3.0 };
        let mut vertex = Vertex::default();
        vertex.level_point = place;
        let point = Point::of(&vertex);
        assert_eq!((point.position, point.vertex, point.distance), (place, 0, 0.0));
    }

    #[test]
    fn ammo_that_is_there() {
        let kinds = c"ammo_a, ammo_b ,ammo_c";
        assert_eq!(kind_of_ammo(kinds.as_ptr(), 1).unwrap(), b"ammo_b\0");
        assert_eq!(kind_of_ammo(kinds.as_ptr(), u32::MAX).unwrap(), b"ammo_c\0");
        assert_eq!(kind_of_ammo(c"".as_ptr(), 0), None);
        assert_eq!(kind_of_ammo(c"ammo_a, ,".as_ptr(), 1), None);
        assert_eq!(kind_of_ammo(ptr::null(), 0), None);
    }
}
