//! The objects and paths in files with spawns: those of single levels, `spawns\<level>\*.spawn` and `*.game`, and those
//! of packs. Which are read, which are left out, and where they are put.

use super::host::{
    bytes, cut, level_id, name_of, open_spawn, show, spawn_files, value, Game, Made, Opened, Spawns, Thing, ALIFE, CHANGER, CREATURE, DYNAMIC,
    GRAPH_POINT,
};
use super::packs::{Count, Drift, Packs, Place};
use super::rules::{level_of_file, packet_vertex};
use super::templates::{Id, Templates, NO_ID, NO_STORY};
use crate::core_code::stream::Reader;
use crate::core_math::class_of;
use crate::file_system::game::GameFile;
use crate::math::Vec3;
use crate::navigation::paths::{Paths, Way, NOWHERE};
use crate::navigation::whole_map::Map;
use crate::net_packet::{NetPacket, NET_PACKET_SIZE_LIMIT};

/// Kinds of packets
const M_UPDATE: u16 = 0;
const M_SPAWN: u16 = 1;
/// The sizes of the buffers for names in the engine
const SECTION_ROOM: u32 = 64;
const NAME_ROOM: u32 = 256;
/// All templates: no bound for [`Templates::same`]
pub(super) const ALL: u32 = u32::MAX;

/// Why something is not taken in
#[derive(Debug, PartialEq)]
pub(super) enum Refused {
    /// The graph of the game does not have this level.
    NoLevel(Vec<u8>),
    Because(String),
}

fn because(why: impl Into<String>) -> Refused {
    Refused::Because(cut(why.into()))
}

/// The objects of a new game while they are changed
pub(super) struct Objects<'a> {
    pub(super) game: &'a Game<'a>,
    pub(super) graph: &'a Map,
    pub(super) spawns: Spawns,
    pub(super) list: Templates,
}

// ---- places ----

/// Puts an object at the vertex of a level that is nearest to a place. C++ finds its exact place on the map for
/// characters once the level is loaded.
pub(super) fn relocate(thing: &mut Thing, graph: &Map, level: u32, position: Vec3) -> Result<(), String> {
    let (vertex, node, distance) = graph.nearest(level, position).ok_or_else(|| format!("level {level} has no graph vertices"))?;
    let look = &mut thing.look;
    (look.position, look.vertex, look.node, look.distance) = (position, vertex, node, distance);
    Ok(())
}

/// The numbers of where a level changer leads to are those of its author's graph. Finds them anew, from the name of
/// the level and the place
pub(super) fn resolve_destination(thing: &mut Thing, graph: &Map) -> Result<(), Refused> {
    let to = thing.look.leads_to();
    let level = level_id(graph, to).ok_or_else(|| Refused::NoLevel(to.into()))?;
    let Some((vertex, node, _)) = graph.nearest(level, thing.look.dest_position) else {
        return Err(because(format!("destination level '{}' has no graph vertices", show(to))));
    };
    (thing.look.dest_vertex, thing.look.dest_node) = (vertex, node);
    Ok(())
}

impl Objects<'_> {
    /// Whether an object that was read can be one that a new game starts with
    fn prepare(&self, thing: &mut Thing) -> Result<(), Refused> {
        if thing.look.is(CREATURE) {
            return Err(because("creatures are spawned by scripts, not from spawn files"));
        }
        if !thing.look.is(DYNAMIC) {
            return Err(because("not an alife object"));
        }
        if thing.look.parent != u32::from(u16::MAX) {
            return Err(because("nested in another object (ID_Parent), not supported"));
        }
        if self.list.next == NO_ID {
            return Err(because("no free spawn ids left"));
        }
        if thing.look.is(CHANGER) {
            resolve_destination(thing, self.graph)
        } else {
            Ok(())
        }
    }

    fn register(&mut self, mut thing: Thing, source: &str) -> Id {
        let name = show(thing.look.name());
        let [story, spawn_story] = self.list.claim_stories(&thing);
        if !story {
            self.game.say(&format!("! [spawn_overlays] {source}: {name} story_id {} is already taken, cleared", thing.look.story as i32));
            thing.look.story = NO_STORY;
        }
        if !spawn_story {
            let id = thing.look.spawn_story as i32;
            self.game.say(&format!("! [spawn_overlays] {source}: {name} spawn_story_id {id} is already taken, cleared"));
            thing.look.spawn_story = NO_STORY;
        }
        self.game.put(&mut thing);
        let id = self.list.add(thing, source);
        self.spawns.add(&thing, id);
        id
    }

    /// Takes in a new object, near its place on this level
    pub(super) fn add(&mut self, thing: &mut Thing, level: u32, source: &str) -> Result<Id, Refused> {
        self.prepare(thing)?;
        let position = thing.look.position;
        relocate(thing, self.graph, level, position).map_err(because)?;
        Ok(self.register(*thing, source))
    }

    pub(super) fn is_there(&self, name: &[u8], level: u32, position: Vec3) -> bool {
        self.list.same(self.graph, name, level, position, ALL).is_some()
    }
}

// ---- packets ----

/// `create_from_packet`
fn make(game: &Game, bytes: &[u8]) -> Result<Thing, String> {
    let mut packet = NetPacket::new();
    packet.construct(bytes).map_err(|_| "too long")?;
    if packet.r_begin().0 != M_SPAWN {
        return Err("not an M_SPAWN packet".into());
    }
    let section = packet.r_string_z_s(SECTION_ROOM).map_err(|_| "the packet has no section that can be read")?;
    game.make(&section, &packet).map_err(|why| match why {
        Made::NoSection => format!("section '{}' is not in system.ltx", show(&section)),
        _ => format!("'{}' has an unreadable spawn packet", show(&section)),
    })
}

/// What can be told of an object before it is made. Those that are not needed are never made: for a class of the
/// scripts that would run them, and they may read configs.
struct Head {
    section: Vec<u8>,
    position: Vec3,
    /// In the graph of the pack, [`NOWHERE`] if it cannot be told
    vertex: u32,
}

/// The packet of a record of `all.spawn`, whose first chunk is its size and the packet, and what it begins with. The
/// name also if something is wrong
fn read_head(record: &[u8]) -> (Vec<u8>, Result<(Vec<u8>, Head), String>) {
    let mut name = Vec::new();
    let head = (|| {
        let packet = sized_packet(record, 0)?.ok_or("no spawn packet")?;
        let mut p = NetPacket::new();
        p.construct(&packet).map_err(|_| "too long")?;
        if p.r_begin().0 != M_SPAWN {
            return Err("not an M_SPAWN packet".into());
        }
        let broken = |_| "the beginning of the packet cannot be read";
        let section = p.r_string_z_s(SECTION_ROOM).map_err(broken)?;
        name = p.r_string_z_s(NAME_ROOM).map_err(broken)?;
        p.r_u16().map_err(broken)?; // the kind of game and the way to come back
        let [x, y, z] = p.r_vec3().map_err(broken)?;
        let rest = packet.get(p.r_tell() as usize..).unwrap_or(&[]);
        let vertex = packet_vertex(rest).map_or(NOWHERE, u32::from);
        Ok((packet, Head { section, position: Vec3::new(x, y, z), vertex }))
    })();
    (name, head)
}

/// A chunk of a record: a size and as many bytes. `None` if there is no such chunk
fn sized_packet(record: &[u8], id: u32) -> Result<Option<Vec<u8>>, String> {
    let chunk = Reader::new(record).and_then(|mut r| r.open_chunk(id)).unwrap_or(None);
    let Some(chunk) = chunk else { return Ok(None) };
    let (size, rest) = match chunk.data() {
        [a, b, rest @ ..] => (u16::from_le_bytes([*a, *b]) as usize, rest),
        _ => (0, &[][..]),
    };
    match rest.get(..size) {
        Some(packet) if size <= NET_PACKET_SIZE_LIMIT => Ok(Some(packet.to_vec())),
        _ => Err(format!("spawn packet of {size} bytes is corrupt")),
    }
}

/// Calls `each` with the number and the bytes of every chunk.
fn each_chunk(data: &[u8], mut each: impl FnMut(u32, &[u8])) {
    let Ok(mut reader) = Reader::new(data) else { return };
    let mut end = None;
    while let Ok(Some((id, chunk))) = reader.open_chunk_iterator(end) {
        end = Some(chunk.end);
        each(id, chunk.data());
    }
}

fn chunk(data: &[u8], id: u32) -> Option<Vec<u8>> {
    Some(Reader::new(data).ok()?.open_chunk(id).ok()??.into_data().into_owned())
}

/// The chunk of an `all.spawn` with its records, and the records themselves in it
fn records_of(data: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let all = chunk(data, 1)?;
    let records = chunk(&all, 1)?;
    Some((all, records))
}

// ---- what a pack holds ----

/// On which levels of a pack there are objects and paths. Its own numbers of levels
pub(super) struct Content {
    pub(super) records: [bool; 256],
    pub(super) paths: [bool; 256],
    /// Objects whose level cannot be told: they count for all
    pub(super) unplaced: u32,
}

/// The paths of a pack, if they can be read
fn paths_of(pack: &Opened) -> Option<Paths> {
    chunk(pack.data(), 3).and_then(|paths| Paths::read(&paths).ok())
}

pub(super) fn content(pack: &Opened) -> Content {
    let mut content = Content { records: [false; 256], paths: [false; 256], unplaced: 0 };
    let graph = &pack.map;
    if let Some((_, records)) = records_of(pack.data()) {
        each_chunk(&records, |_, vertex| {
            let Some(record) = chunk(vertex, 1) else { return };
            match read_head(&record).1.ok().and_then(|(_, head)| graph.level_of(head.vertex)) {
                Some(level) => content.records[level as usize] = true,
                None => content.unplaced += 1,
            }
        });
    }
    for (_, path) in paths_of(pack).unwrap_or_default().iter() {
        if let Some(level) = path.first_crossing().and_then(|v| graph.level_of(v)) {
            content.paths[level as usize] = true;
        }
    }
    content
}

// ---- the objects of packs ----

/// What becomes of a record of a pack
enum Fate {
    /// It is here now.
    Added,
    /// The game has it already.
    Present(Id),
    /// On a level that another pack has built anew
    Elsewhere,
    /// Its name, and the level
    NoLevel(Vec<u8>, Vec<u8>),
    Skipped(String),
}

impl Objects<'_> {
    /// The level changers of the engine and of the scripts
    fn is_changer_section(&self, section: &[u8]) -> bool {
        let class = |section: &[u8]| value(self.game.system, section, b"class").map(|c| class_of(c.unwrap_or(b"")));
        class(section).is_some_and(|own| own == class_of(b"LVLCHNGR") || class(b"level_changer") == Some(own))
    }

    /// The object that is there already, if it can be
    fn present(&self, packs: &Packs, pack: usize, vertex: u32, end: Id, name: &[u8], position: Vec3) -> Option<Id> {
        let level = packs.packs[pack].level_known(vertex)?;
        self.list.same(self.graph, name, level, position, end.into())
    }

    fn read_record(&self, packs: &Packs, pack: usize, record: &[u8], end: Id) -> Result<Thing, Fate> {
        let (name, head) = read_head(record);
        let (packet, head) = head.map_err(|why| Fate::Skipped(cut(why)))?;
        let place = packs.packs[pack].place(head.vertex);
        if let Place::NoLevel(level) = place {
            return Err(Fate::NoLevel(name, level.into()));
        }
        if place != Place::Outside {
            if let Some(there) = self.present(packs, pack, head.vertex, end, &name, head.position) {
                return Err(Fate::Present(there));
            }
            if !self.is_changer_section(&head.section) && packs.elsewhere(pack, false, head.vertex) {
                return Err(Fate::Elsewhere);
            }
        }
        let mut thing = make(self.game, &packet).map_err(|why| Fate::Skipped(cut(format!("{}: {why}", show(&name)))))?;
        if head.vertex == NOWHERE && thing.look.is(ALIFE) {
            let vertex = thing.look.vertex;
            let fate = if let Some(there) = self.present(packs, pack, vertex, end, &name, head.position) {
                Some(Fate::Present(there))
            } else if !thing.look.is(CHANGER) && packs.elsewhere(pack, false, vertex) {
                Some(Fate::Elsewhere)
            } else {
                None
            };
            if let Some(fate) = fate {
                self.game.destroy(thing);
                return Err(fate);
            }
        }
        if let Ok(Some(update)) = sized_packet(record, 1) {
            let mut p = NetPacket::new();
            if update.len() >= 2 && p.construct(&update).is_ok() && p.r_begin().0 == M_UPDATE {
                self.game.update(&mut thing, &update);
            }
        }
        Ok(thing)
    }

    /// Where an object of a pack is in the graph of the game: exactly there, or at the nearest vertex of its level
    fn put_in_place(&self, packs: &Packs, pack: usize, thing: &mut Thing) -> Result<(), Refused> {
        let (vertex, near) = resolve(packs, pack, self.graph, thing.look.vertex, thing.look.position)?;
        thing.look.vertex = vertex;
        if let Some((node, distance)) = near {
            (thing.look.node, thing.look.distance) = (node, distance);
        }
        Ok(())
    }

    fn add_record(&mut self, packs: &mut Packs, pack: usize, record: &[u8], own_id: u32, end: Id) -> Fate {
        let mut thing = match self.read_record(packs, pack, record, end) {
            Ok(thing) => thing,
            Err(fate) => return fate,
        };
        if thing.look.is(CHANGER) && packs.foreign_changer(pack, thing.look.vertex, level_id(self.graph, thing.look.leads_to())) {
            self.game.destroy(thing);
            return Fate::Elsewhere;
        }
        if let Err(why) = self.prepare(&mut thing).and_then(|()| self.put_in_place(packs, pack, &mut thing)) {
            let name = thing.look.name().to_vec();
            let fate = match why {
                Refused::NoLevel(level) => Fate::NoLevel(name, level),
                Refused::Because(why) => Fate::Skipped(format!("{} ({}): {why}", show(&name), show(thing.look.section_name()))),
            };
            self.game.destroy(thing);
            return fate;
        }
        let id = self.register(thing, &show(&packs.packs[pack].name));
        let level = self.graph.level_of(thing.look.vertex).unwrap_or(0);
        let own = &mut packs.packs[pack];
        if !own.has_added(level) {
            // Does it look like one of the game's that the pack's author has renamed or moved?
            let from = self.list.drift(self.graph, &thing, end, own.brings_objects_of(level));
            if from.renamed != NO_ID {
                own.drifted(Drift { added: id, base: from.renamed, distance: from.distance, moved: false });
            }
            if from.moved != NO_ID {
                own.drifted(Drift { added: id, base: from.moved, distance: 0.0, moved: true });
            }
        }
        own.saved_object(own_id, id);
        Fate::Added
    }

    /// Adds the objects of all packs that the game lacks. How many
    pub(super) fn add_packs(&mut self, packs: &mut Packs) -> u32 {
        packs.find_levels(self.graph);
        let mut added = 0;
        for number in 0..packs.packs.len() {
            let pack = &mut packs.packs[number];
            let file = show(&pack.name);
            let Some((all, records)) = pack.opened.as_ref().and_then(|o| records_of(o.data())) else {
                let mark = if pack.adds() { '!' } else { '*' };
                self.game.say(&format!("{mark} [spawn_overlays] pack {file}: no spawn records"));
                continue;
            };
            let end = self.list.next;
            let count = chunk(&all, 0).and_then(|c| Some(u32::from_le_bytes(c.get(..4)?.try_into().ok()?)));
            pack.begin_saved(self.game, self.graph, count.unwrap_or(0));
            each_chunk(&records, |_, vertex| {
                let Some(record) = chunk(vertex, 1) else { return };
                let own_id = chunk(vertex, 0).and_then(|c| Some(u16::from_le_bytes([*c.first()?, *c.get(1)?])));
                let own_id = own_id.map_or(u32::MAX, u32::from);
                let what = match self.add_record(packs, number, &record, own_id, end) {
                    Fate::Added => {
                        added += 1;
                        Count::Objects
                    }
                    Fate::Present(there) => {
                        packs.packs[number].saved_object(own_id, there);
                        Count::Present
                    }
                    Fate::Elsewhere => Count::RecordsElsewhere,
                    Fate::NoLevel(name, level) => {
                        if !packs.no_level(number, false, &level) {
                            let (name, level) = (show(&name), show(&level));
                            self.game.say(&format!("- [spawn_overlays] pack {file}: {name} is on level '{level}' which is not installed, skipped"));
                        }
                        return;
                    }
                    Fate::Skipped(why) => {
                        self.game.say(&format!("! [spawn_overlays] pack {file}: {why}"));
                        Count::Skipped
                    }
                };
                packs.packs[number].tally(what, 1);
            });
        }
        added
    }

    /// Says in the log which objects of packs still look like one of the game's that was renamed or moved.
    pub(super) fn report_drift(&self, packs: &Packs) {
        for pack in &packs.packs {
            let file = show(&pack.name);
            for drift in pack.drifts() {
                let (Some(added), Some(base)) = (self.list.all.get(&drift.added), self.list.all.get(&drift.base)) else { continue };
                let level = |thing: &Thing| self.graph.level_of(thing.look.vertex).map_or(String::new(), |l| name_of(self.graph, l));
                let (name, on) = (show(added.thing.look.name()), level(&added.thing));
                self.game.say(&if drift.moved {
                    format!(
                        "! [spawn_overlays] pack {file}: {name} added on {on}; the base has it on {} - moved? list it in [spawn_replace] if so",
                        level(&base.thing)
                    )
                } else {
                    format!(
                        "! [spawn_overlays] pack {file}: {name} ({}) added {:.1} m from {} on {on} - the same object renamed? remove the old name in [spawn_remove] if so",
                        show(added.thing.look.section_name()), drift.distance, show(base.thing.look.name())
                    )
                });
            }
        }
    }
}

/// The vertex of the game for one of a pack. If the level did not come from the pack it is the nearest one, and its
/// node and distance come with it.
fn resolve(packs: &Packs, pack: usize, graph: &Map, vertex: u32, position: Vec3) -> Result<(u32, Option<(u32, f32)>), Refused> {
    match packs.packs[pack].place(vertex) {
        Place::Exact(there) => Ok((there, None)),
        Place::Outside => Err(because("vertex is outside the pack graph")),
        Place::Unknown => Err(because("vertex references an unknown level in the pack graph")),
        Place::NoLevel(name) => Err(Refused::NoLevel(name.into())),
        Place::Near(level, name) => match graph.nearest(level, position) {
            Some((there, node, distance)) => Ok((there, Some((node, distance)))),
            None => Err(because(format!("level '{}' has no graph vertices", show(name)))),
        },
    }
}

// ---- the paths of packs ----

/// The paths of a game while they are changed
pub(super) struct GamePaths<'a> {
    pub(super) game: &'a Game<'a>,
    pub(super) graph: &'a Map,
    pub(super) storage: &'a mut Paths,
}

/// A point that is not on the map for characters is used by its place only and stays as it is.
fn renumber(packs: &mut Packs, pack: usize, graph: &Map, path: &mut Way) -> Result<(), Refused> {
    for i in 0..path.points().len() {
        let point = path.points()[i];
        if point.cell == NOWHERE {
            packs.packs[pack].tally(Count::PointsOffMap, 1);
            continue;
        }
        let (vertex, near) = resolve(packs, pack, graph, path.more()[i].crossing.into(), point.position)?;
        path.relocate(i, graph, vertex, near.is_some());
    }
    Ok(())
}

impl GamePaths<'_> {
    /// Adds the paths of all packs whose names are new. How many
    pub(super) fn add_packs(&mut self, packs: &mut Packs) -> u32 {
        packs.find_levels(self.graph);
        for number in 0..packs.packs.len() {
            for (level, takes_paths) in packs.substituted(number) {
                if takes_paths {
                    let erased = self.storage.erase_level(self.graph, level, true);
                    self.game.say(&format!(
                        "* [spawn_overlays] pack {}: level '{}' rebuilt, -{erased} compiled paths on it (the pack's are taken)",
                        show(&packs.packs[number].name),
                        name_of(self.graph, level)
                    ));
                }
                self.storage.loosen(self.graph, level);
            }
        }
        let mut total = 0;
        for number in 0..packs.packs.len() {
            let file = show(&packs.packs[number].name);
            let Some(mut paths) = packs.packs[number].opened.as_ref().and_then(paths_of) else { continue };
            let elsewhere = |path: &Way| path.first_crossing().is_some_and(|v| packs.elsewhere(number, true, v));
            let away: Vec<Vec<u8>> = paths.iter().filter(|(_, path)| elsewhere(path)).map(|(name, _)| name.to_vec()).collect();
            away.iter().for_each(|name| paths.erase(name));
            packs.packs[number].tally(Count::PathsElsewhere, away.len() as u32);

            let mut added = 0;
            for name in self.storage.merge(&mut paths) {
                let text = show(&name);
                match self.storage.find_mut(&name).map_or(Ok(()), |path| renumber(packs, number, self.graph, path)) {
                    Ok(()) => {
                        added += 1;
                        continue;
                    }
                    Err(Refused::Because(why)) => self.game.say(&format!("! [spawn_overlays] pack {file}: path {text}: {why}, skipped")),
                    Err(Refused::NoLevel(level)) => {
                        if !packs.no_level(number, true, &level) {
                            let level = show(&level);
                            self.game
                                .say(&format!("- [spawn_overlays] pack {file}: path {text} is on level '{level}' which is not installed, skipped"));
                        }
                    }
                }
                self.storage.erase(&name);
            }
            packs.packs[number].tally(Count::Paths, added);
            total += added;
        }
        total
    }

    /// Adds the paths of files for single levels whose names are new. How many
    pub(super) fn add_files(&mut self) -> u32 {
        let mut added = 0;
        for file in level_files(self.game, self.graph, b"*.game") {
            let Some(open) = file.open(self.game) else { continue };
            let (mut paths, bad) = Paths::read_fragment(&open, self.graph, file.level, &file.name);
            let new = self.storage.merge(&mut paths).len() as u32;
            let known = paths.len();
            added += new;
            self.game.say(&format!(
                "* [spawn_overlays] spawns\\{}: +{new} paths on {}, {known} already present, {bad} skipped",
                file.name, file.level_name
            ));
        }
        added
    }
}

// ---- files of single levels ----

struct LevelFile {
    name: String,
    level: u32,
    level_name: String,
}

/// Those whose level the game has. The log names the others as soon as they come up, so this is not a list.
fn level_files<'a>(game: &'a Game, graph: &'a Map, mask: &[u8]) -> impl Iterator<Item = LevelFile> + 'a {
    spawn_files(mask).into_iter().filter_map(|file| {
        let level_name = level_of_file(&file)?;
        let (name, shown) = (show(&file), show(level_name));
        let level = level_id(graph, level_name);
        if level.is_none() {
            game.say(&format!("- [spawn_overlays] spawns\\{name}: level '{shown}' is not installed, skipped"));
        }
        level.map(|level| LevelFile { name, level, level_name: shown })
    })
}

impl LevelFile {
    fn open(&self, game: &Game) -> Option<GameFile> {
        let file = open_spawn(&bytes(&self.name));
        if file.is_none() {
            game.say(&format!("! [spawn_overlays] spawns\\{}: cannot open", self.name));
        }
        file
    }
}

impl Objects<'_> {
    /// Adds the objects of files for single levels that are not there yet. Each chunk is one packet. How many
    pub(super) fn add_files(&mut self) -> u32 {
        let mut total = 0;
        for of_level in level_files(self.game, self.graph, b"*.spawn") {
            let Some(open) = of_level.open(self.game) else { continue };
            let LevelFile { name: file, level, level_name } = &of_level;
            let [mut added, mut present, mut skipped, mut graph_points] = [0; 4];
            each_chunk(&open, |id, packet| {
                let made = match packet.len() {
                    0 => Err("empty spawn packet".to_string()),
                    size if size > NET_PACKET_SIZE_LIMIT => Err(format!("record of {size} bytes exceeds the packet limit")),
                    _ => make(self.game, packet),
                };
                let mut thing = match made {
                    Ok(thing) => thing,
                    Err(why) => {
                        self.game.say(&format!("! [spawn_overlays] spawns\\{file} #{}: {}", id as i32, cut(why)));
                        skipped += 1;
                        return;
                    }
                };
                if thing.look.is(GRAPH_POINT) {
                    graph_points += 1;
                } else if self.is_there(thing.look.name(), *level, thing.look.position) {
                    present += 1;
                } else {
                    let name = show(thing.look.name());
                    match self.add(&mut thing, *level, file) {
                        Ok(_) => {
                            added += 1;
                            return;
                        }
                        Err(Refused::NoLevel(to)) => self
                            .game
                            .say(&format!("- [spawn_overlays] spawns\\{file}: {name} is on level '{}' which is not installed, skipped", show(&to))),
                        Err(Refused::Because(why)) => {
                            let section = show(thing.look.section_name());
                            self.game.say(&format!("! [spawn_overlays] spawns\\{file}: {name} ({section}): {why}"));
                        }
                    }
                    skipped += 1;
                }
                self.game.destroy(thing);
            });
            total += added;
            self.game.say(&format!(
                "* [spawn_overlays] spawns\\{file}: +{added} templates on {level_name}, {present} already present, {skipped} skipped, {graph_points} graph points ignored"
            ));
        }
        total
    }
}
