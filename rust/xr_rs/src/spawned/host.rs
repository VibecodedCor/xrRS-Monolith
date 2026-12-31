//! What this folder asks the game for: files, settings, the log, and the objects themselves.

use crate::scripts::class_makers::xr_rs_make_server_object;
use crate::entities::body::destroy;
use crate::alife::game::script_version;
use crate::alife::templates::Registry;
use crate::configs::{log, Config};
use crate::core_code::stream::Reader;
use crate::entities::fields::*;
use crate::entities::kinds::Kind;
use crate::entities::packets::done;
use crate::file_system::game::{files, GameFile};
use crate::math::Vec3;
use crate::navigation::whole_map::Map;
use crate::net_packet::{NetPacket, Result as Written};
use crate::scripts::engine::{engine, is_there};
use crate::scripts::lua::{self, lua};
use std::ffi::{c_char, CStr, CString};

pub(crate) type Guid = [u64; 2];
type Text = *const c_char;
type Object = *mut AbstractFields;
/// `string256`
pub(super) const ROOM: usize = 256;
/// `SPAWN_VERSION`, of new objects
const VERSION: u16 = 128;
const M_UPDATE: u16 = 0;

// What an object is: bits of `Look::kind`
pub(super) const ALIFE: u32 = 1;
pub(super) const CHANGER: u32 = 2;
pub(super) const SHAPED: u32 = 4;
pub(super) const RESTRICTOR: u32 = 8;
pub(super) const SMART_COVER: u32 = 16;
pub(super) const TERRAIN: u32 = 32;
pub(super) const DYNAMIC: u32 = 64;
pub(super) const CREATURE: u32 = 128;
pub(super) const ACTOR: u32 = 256;
pub(super) const GRAPH_POINT: u32 = 512;

/// The members of an object that count here. Those that its kind does not have are not used.
#[derive(Clone, Copy)]
pub struct Look {
    pub(super) kind: u32,
    /// 0xffff: it is in no other
    pub(super) parent: u32,
    // The texts are the object's own, which change with it.
    name: Text,
    pub(super) section: Text,
    /// The level that a level changer leads to, and the description of a smart cover
    pub(super) dest_level: Text,
    description: Text,
    pub(super) angle: Vec3,
    pub(super) position: Vec3,
    pub(super) vertex: u32,
    pub(super) node: u32,
    pub(super) distance: f32,
    pub(super) story: u32,
    pub(super) spawn_story: u32,
    pub(super) flags: u32,
    pub(super) dest_position: Vec3,
    pub(super) dest_angle: Vec3,
    pub(super) dest_vertex: u32,
    pub(super) dest_node: u32,
    pub(super) silent: i32,
    pub(super) restrictor: u32,
    /// A new shape instead of all it has: 1 for a box of this size, 2 for a sphere with this radius
    pub(super) shape: u32,
    pub(super) size: [f32; 3],
    pub(super) hold_time: f32,
    pub(super) enter_distance: f32,
    pub(super) exit_distance: f32,
    pub(super) combat: i32,
    pub(super) fire: i32,
}

/// Which text [`Thing::set_text`] sets
#[derive(Clone, Copy)]
pub enum Which {
    CustomData,
    DestLevel,
    Hint,
}

/// Why there is no object from a packet
#[derive(Clone, Copy, PartialEq)]
pub enum Made {
    NoSection,
    Unreadable,
}

/// The settings that say what mods change
pub struct Game<'a> {
    /// `spawn_overlays.ltx`, if there is one
    pub(super) overlay: Option<Config>,
    /// `game.ltx` and `system.ltx`
    pub(super) game: &'a Config,
    pub(super) system: &'a Config,
}

/// The value of a line: `None` if there is no such line, `Some(None)` if it has no value.
pub(super) fn value<'a>(config: &'a Config, section: &[u8], key: &[u8]) -> Option<Option<&'a [u8]>> {
    let second = &config.section(section)?.line(key)?.second;
    Some((!second.c_text().is_null()).then(|| second.text()))
}

// ---- texts ----

/// The bytes of a text from C++, which have no known encoding, as the characters with these numbers. [`Game::say`] turns
/// them back.
pub(crate) fn show(text: &[u8]) -> String {
    text.iter().map(|&c| c as char).collect()
}

/// The opposite
pub(crate) fn bytes(text: &str) -> Vec<u8> {
    text.chars().map(|c| c as u8).collect()
}

/// As much as fits in a `string256`
pub(crate) fn cut(text: String) -> String {
    text.chars().take(ROOM - 1).collect()
}

/// For C++. No text here has a zero in it, because each came from one that ended with it.
pub(super) fn c_text(text: &[u8]) -> CString {
    CString::new(text).unwrap_or_default()
}

pub(super) unsafe fn text<'a>(p: Text) -> Option<&'a [u8]> {
    (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) }.to_bytes())
}

pub(super) fn place(v: Vec3) -> String {
    format!("[{:.1},{:.1},{:.1}]", v.x, v.y, v.z)
}

// ---- the map of all levels ----

/// The name of a level that there is
pub(super) fn name_of(map: &Map, level: u32) -> String {
    map.level_of_id(level).map_or(String::new(), |l| show(l.name.to_bytes()))
}

/// The number of a level
pub(super) fn level_id(map: &Map, name: &[u8]) -> Option<u32> {
    map.level(name).map(|l| l.id.into())
}

// ---- files ----

/// Those with spawns that fit a mask
pub(super) fn spawn_files(mask: &[u8]) -> Vec<Vec<u8>> {
    files().list(b"$game_spawn$", mask)
}

pub(super) fn open_spawn(name: &[u8]) -> Option<GameFile> {
    files().open(&files().path_in(c"$game_spawn$", name))
}

/// The map for characters of a level that is installed
pub(super) fn open_level_map(name: &[u8]) -> Option<GameFile> {
    let name = [name, b"\\level.ai"].concat();
    if !files().exists(Some(c"$game_levels$"), &name) {
        return None;
    }
    files().open(&files().path_in(c"$game_levels$", &name))
}

/// A file with a pack, and its map of all levels
pub(super) struct Opened {
    /// Lies in `_chunk`, and goes first
    pub(super) map: Box<Map>,
    _chunk: Box<[u8]>,
    file: GameFile,
}

impl Opened {
    /// `None` if it has no map that can be read
    pub(super) fn new(file: GameFile) -> Option<Self> {
        let chunk: Box<[u8]> = Reader::new(&file).ok()?.open_chunk(4).ok()??.into_data().into();
        // SAFETY: the chunk stays where it is as long as the map.
        let map = unsafe { Map::read(&chunk) }.ok()?;
        Some(Opened { map, _chunk: chunk, file })
    }
    pub(super) fn data(&self) -> &[u8] {
        &self.file
    }
}

// ---- objects ----

/// An object, and what is known of it
#[derive(Clone, Copy)]
pub(super) struct Thing {
    pub(super) at: Object,
    pub(super) look: Look,
}

impl Look {
    pub(super) fn is(&self, kind: u32) -> bool {
        self.kind & kind != 0
    }
    pub(super) fn name(&self) -> &[u8] {
        unsafe { text(self.name) }.unwrap_or(b"")
    }
    pub(super) fn section_name(&self) -> &[u8] {
        unsafe { text(self.section) }.unwrap_or(b"")
    }
    pub(super) fn leads_to(&self) -> &[u8] {
        unsafe { text(self.dest_level) }.unwrap_or(b"")
    }
    pub(super) fn description(&self) -> &[u8] {
        unsafe { text(self.description) }.unwrap_or(b"")
    }
    fn empty() -> Self {
        // SAFETY: numbers and null pointers
        unsafe { std::mem::zeroed() }
    }
    #[cfg(test)]
    pub(super) fn example(name: &'static CStr, position: Vec3) -> Self {
        Look { name: name.as_ptr(), position, ..Look::empty() }
    }
}

impl Look {
    fn of(e: Entity) -> Self {
        let all = e.of::<AbstractFields>();
        let mut o = Look {
            parent: all.id_parent.into(),
            name: all.name_replace,
            section: all.name.c_text(),
            angle: all.angle,
            position: all.position,
            ..Look::empty()
        };
        let kinds = [
            (Kind::ALifeObject, ALIFE),
            (Kind::ALifeLevelChanger, CHANGER),
            (Kind::Shape, SHAPED),
            (Kind::ALifeSpaceRestrictor, RESTRICTOR),
            (Kind::SmartCover, SMART_COVER),
            (Kind::ALifeSmartZone, TERRAIN),
            (Kind::ALifeDynamicObject, DYNAMIC),
            (Kind::ALifeCreatureAbstract, CREATURE),
            (Kind::ALifeCreatureActor, ACTOR),
            (Kind::ALifeGraphPoint, GRAPH_POINT),
        ];
        o.kind = kinds.iter().filter(|(kind, _)| e.is(*kind)).map(|(_, bit)| bit).sum();
        if o.is(ALIFE) {
            let alife = e.of::<ALifeObjectFields>();
            (o.vertex, o.node, o.distance) = (alife.graph_id.into(), alife.node_id, alife.distance);
            (o.story, o.spawn_story, o.flags) = (alife.story_id, alife.spawn_story_id, alife.flags);
        }
        if o.is(CHANGER) {
            let changer = e.of::<ALifeLevelChangerFields>();
            (o.dest_level, o.dest_position, o.dest_angle) = (changer.level_name.c_text(), changer.next_position, changer.angles);
            (o.dest_vertex, o.dest_node, o.silent) = (changer.next_graph_id.into(), changer.next_node_id, changer.silent_mode);
        }
        if o.is(RESTRICTOR) {
            o.restrictor = e.of::<ALifeSpaceRestrictorFields>().restrictor_type.into();
        }
        if o.is(SMART_COVER) {
            let cover = e.of::<SmartCoverFields>();
            (o.description, o.hold_time) = (cover.description.c_text(), cover.hold_position_time);
            (o.enter_distance, o.exit_distance) = (cover.enter_min_enemy_distance, cover.exit_min_enemy_distance);
            (o.combat, o.fire) = (cover.is_combat_cover, cover.can_fire);
        }
        o
    }

    /// Writes the numbers back. The texts are the object's own already.
    fn put(&self, e: Entity) {
        let all = e.of::<AbstractFields>();
        (all.angle, all.position) = (self.angle, self.position);
        if self.is(ALIFE) {
            let alife = e.of::<ALifeObjectFields>();
            (alife.graph_id, alife.node_id, alife.distance) = (self.vertex as u16, self.node, self.distance);
            (alife.story_id, alife.spawn_story_id, alife.flags) = (self.story, self.spawn_story, self.flags);
        }
        if self.is(CHANGER) {
            let changer = e.of::<ALifeLevelChangerFields>();
            (changer.next_position, changer.angles) = (self.dest_position, self.dest_angle);
            (changer.next_graph_id, changer.next_node_id, changer.silent_mode) = (self.dest_vertex as u16, self.dest_node, self.silent);
        }
        if self.shape != 0 && self.is(SHAPED) {
            let [x, y, z] = self.size;
            let mut data = [[0.0; 4]; 4];
            let kind = if self.shape == 1 {
                (data[0][0], data[1][1], data[2][2], data[3][3]) = (x, y, z, 1.0);
                BOX
            } else {
                data[0][3] = x;
                BALL
            };
            e.of::<ShapeFields>().shapes.resize(1)[0] = Shape { kind, data };
        }
        if self.is(RESTRICTOR) {
            e.of::<ALifeSpaceRestrictorFields>().restrictor_type = self.restrictor as u8;
        }
        if self.is(SMART_COVER) {
            let cover = e.of::<SmartCoverFields>();
            cover.hold_position_time = self.hold_time;
            (cover.enter_min_enemy_distance, cover.exit_min_enemy_distance) = (self.enter_distance, self.exit_distance);
            (cover.is_combat_cover, cover.can_fire) = (self.combat, self.fire);
        }
    }
}

const BALL: u8 = 0;
const BOX: u8 = 1;

// The objects here are those of the list, or new ones that nobody else has. Scripts run when one is made, reads a state or goes, and
// nothing of its fields is held then.
impl Thing {
    fn new(at: Object) -> Thing {
        // SAFETY: see above
        Thing { at, look: Look::of(unsafe { Entity::new(at) }) }
    }
    fn entity(&self) -> Entity<'_> {
        // SAFETY: see above
        unsafe { Entity::new(self.at) }
    }
}

/// `text` as `STATE_Read` of an object finds it, behind the state that the engine wrote
fn state_again(e: Entity, class: Kind, write_rest: impl FnOnce(&mut NetPacket) -> Written<()>) {
    let mut packet = NetPacket::new();
    packet.write_start();
    // SAFETY: see above
    unsafe {
        e.own_state_write(class, &mut *packet);
        done(write_rest(&mut packet).map_err(Into::into), e.label());
        packet.read_start();
        let size = packet.count as u16;
        e.state_read(&mut *packet, size);
    }
}

impl<'a> Game<'a> {
    /// `tells`: that there is no overlay goes into the log.
    pub(crate) fn new(game: &'a Config, system: &'a Config, tells: bool) -> Self {
        let name = files().path_in(c"$game_config$", b"spawn_overlays.ltx");
        let overlay = files().exists(None, &name).then(|| Config::of_file(&name));
        if tells && overlay.is_none() {
            log(b"* [spawn_overlays] spawn_overlays.ltx not found: graph_links/graph_unlinks/spawn_remove/spawn_add/spawn_patch are off; level packs, spawns\\<level>\\*.spawn and *.game fragments, offset sync and patrol_paths.ltx 'level =' sections still apply");
        }
        Game { overlay, game, system }
    }
}

impl Game<'_> {
    pub(super) fn say(&self, text: &str) {
        self.say_bytes(&bytes(text));
    }
    pub(super) fn say_bytes(&self, text: &[u8]) {
        log(text);
    }

    // ---- objects ----

    /// Writes the numbers back.
    pub(super) fn put(&self, thing: &mut Thing) {
        thing.look.put(thing.entity());
        thing.look.shape = 0;
    }
    /// Does something with an object that also changes what is known of it.
    fn change(&self, thing: &mut Thing, act: impl FnOnce(Entity)) {
        self.put(thing);
        act(thing.entity());
        *thing = Thing::new(thing.at);
    }
    pub(super) fn set_text(&self, thing: &mut Thing, which: Which, value: &[u8]) {
        let value = c_text(value);
        self.change(thing, |e| match which {
            Which::CustomData => {
                let all = e.of::<AbstractFields>();
                set_text(&mut all.ini_string, value.as_ptr());
                drop_ini(&mut all.ini_file);
            }
            Which::DestLevel => set_text(&mut e.of::<ALifeLevelChangerFields>().level_name, value.as_ptr()),
            // The script's own STATE_Read takes the hint from behind the state of the engine
            Which::Hint => state_again(e, Kind::ALifeLevelChanger, |p| {
                p.w_u8(1)?;
                p.w_string_z(value.to_bytes())?;
                p.w_u16((1 + value.as_bytes_with_nul().len()) as u16)
            }),
        });
    }
    /// The state of the engine and what `se_smart_cover` has behind it: the description and which loopholes are open. The script's own
    /// STATE_Read fills its table from that, as when the cover comes from a save.
    pub(super) fn set_cover(&self, thing: &mut Thing, description: &[u8], loopholes: &[Vec<u8>], open: &[u8]) {
        self.change(thing, |e| {
            set_text(&mut e.of::<SmartCoverFields>().description, c_text(description).as_ptr());
            let all = e.of::<AbstractFields>();
            // SAFETY: a function of the game
            (all.version, all.script_version) = (VERSION, script_version());
            state_again(e, Kind::SmartCover, |p| {
                p.w_string_z(description)?;
                p.w_u8(loopholes.len() as u8)?;
                loopholes.iter().zip(open).try_for_each(|(loophole, &open)| {
                    p.w_string_z(loophole)?;
                    p.w_u8(open)
                })
            });
        });
    }
    /// The loopholes of `smart_covers.descriptions[description]`, if the scripts have it
    pub(super) fn loopholes(&self, description: &[u8]) -> Option<Vec<Vec<u8>>> {
        // SAFETY: scripts run. The stack is as before in the end.
        unsafe {
            if !is_there() || !engine().find(b"smart_covers.descriptions", lua::TABLE) {
                return None;
            }
            let (l, lua) = (engine().vm(), lua());
            let bottom = (lua.gettop)(l) - 1;
            // What the table at the top has under a name
            let get = |name: &[u8]| {
                lua.push(l, name);
                (lua.gettable)(l, -2);
                (lua.kind)(l, -1)
            };
            let mut found = None;
            if get(description) == lua::TABLE && get(b"loopholes") == lua::TABLE {
                let mut names = Vec::new();
                (lua.pushnil)(l);
                while (lua.next)(l, -2) != 0 {
                    if (lua.kind)(l, -1) == lua::TABLE {
                        if get(b"id") == lua::STRING {
                            names.extend(lua.text(l, -1).map(<[u8]>::to_vec));
                        }
                        lua.pop(l, 1);
                    }
                    lua.pop(l, 1);
                }
                found = Some(names);
            }
            (lua.settop)(l, bottom);
            found
        }
    }
    /// From a whole packet, which begins with the section
    pub(super) fn make(&self, section: &[u8], packet: &NetPacket) -> Result<Thing, Made> {
        let at = make(section).ok_or(Made::NoSection)?;
        let mut again = NetPacket::new();
        // SAFETY: a new object
        let is_read = again.construct(packet.bytes()).is_ok() && unsafe { Entity::new(at).spawn_read(&mut *again) };
        if !is_read {
            delete(at);
            return Err(Made::Unreadable);
        }
        Ok(Thing::new(at))
    }
    /// One of `[spawn_add@]`. `None` if there is no class for the section
    pub(super) fn make_new(&self, section: &[u8], name: &[u8], place: Vec3) -> Option<Thing> {
        let at = make(section)?;
        // SAFETY: a new object
        let all = unsafe { Entity::new(at) }.of::<AbstractFields>();
        (all.rp, all.version, all.position) = (0xff, VERSION, place);
        set_own_text(&mut all.name_replace, c_text(name).as_ptr());
        Some(Thing::new(at))
    }
    /// The packet of what changes while the game runs
    pub(super) fn update(&self, thing: &mut Thing, packet: &[u8]) {
        let mut p = NetPacket::new();
        if p.construct(packet).is_ok() && p.r_begin().0 == M_UPDATE {
            // SAFETY: see above
            unsafe { thing.entity().update_read(&mut *p) };
        }
        *thing = Thing::new(thing.at);
    }
    pub(super) fn destroy(&self, thing: Thing) {
        delete(thing.at);
    }
    /// A line of the object's own config
    pub(super) fn own_line(&self, thing: &Thing, section: &[u8], key: &[u8]) -> Option<Vec<u8>> {
        // SAFETY: the config is the object's.
        value(unsafe { thing.entity().ini() }, section, key).flatten().map(<[u8]>::to_vec)
    }
    /// The radius of each sphere and the sides of each box of a level changer
    pub(super) fn shapes(&self, thing: &Thing) -> Vec<Result<f32, [Vec3; 3]>> {
        let side = |[x, y, z, _]: [f32; 4]| Vec3::new(x, y, z);
        let shapes = thing.entity().of::<ShapeFields>().shapes.all().iter();
        shapes.map(|s| if s.kind == BALL { Ok(s.data[0][3]) } else { Err([side(s.data[0]), side(s.data[1]), side(s.data[2])]) }).collect()
    }
}

/// An object without a place in any list. `None` if there is no class for the section
pub(crate) fn make(section: &[u8]) -> Option<Object> {
    // SAFETY: scripts run, and nothing is borrowed.
    let at = unsafe { xr_rs_make_server_object(c_text(section).as_ptr()) };
    (!at.is_null()).then_some(at)
}

pub(crate) fn delete(object: Object) {
    // SAFETY: as above, and nobody has it any more.
    unsafe { destroy(object.cast()) }
}

/// The objects of the game, where they are
#[derive(Clone, Copy)]
pub(crate) struct Spawns(pub(crate) *mut Registry);

impl Spawns {
    fn list<'a>(self) -> &'a mut Registry {
        // SAFETY: whoever changes them waits, and nobody else has them yet.
        unsafe { &mut *self.0 }
    }
    pub(super) fn all(self) -> Vec<(u16, Thing)> {
        self.list().objects().map(|(id, at)| (id, Thing::new(at))).collect()
    }
    pub(super) fn add(self, thing: &Thing, id: u16) {
        thing.entity().of::<AbstractFields>().spawn_id = id;
        self.list().add(id, thing.at);
    }
    /// The object goes too.
    pub(super) fn remove(self, id: u16) {
        if let Some(at) = self.list().remove(id) {
            delete(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_stay_as_they_are() {
        let text = b"\xe0\xff level %s";
        assert_eq!(bytes(&show(text)), text);
        assert_eq!(cut("\u{e0}".repeat(300)).chars().count(), 255);
    }
}
