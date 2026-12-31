//! Packs of levels: further `all.spawn` files whose levels, objects and paths join those of the game. Which levels are
//! added or built anew and by which number, where a vertex of a pack is in the graph of the game, what comes from
//! which pack, what is translated for an old saved game, and what the log says of all this.

use std::collections::BTreeMap;

use super::assembly::{no_ids, nodes, Assembly};
use super::host::{cut, level_id, open_level_map, open_spawn, show, spawn_files, value, Game, Guid, Opened};
use super::records::{content, Content};
use super::rules::{free_level_id, pack_level, PackLevel};
use crate::core_code::stream::Reader;
use crate::crc::checksum as crc;
use crate::math::Vec3;
use crate::navigation::graph_builder::Appended;
use crate::navigation::whole_map::{self, Map};
use crate::num;

/// No vertex, and no number
const NONE: u32 = u32::MAX;
const NO_ID: u16 = u16::MAX;
/// The number that stands for no level
const NO_LEVEL: u32 = 255;
/// The versions of `level.ai` that `CLevelGraph` can load
const LOADABLE: [u32; 2] = [10, 11];
/// `sizeof(hdrNODES)`
const MAP_HEADER: usize = 56;
/// Where its number is in it
const MAP_GUID: usize = 40;

/// By which number `game.ltx` wants a level
#[derive(Clone, Copy, Debug, PartialEq)]
enum Listed {
    Missing,
    Number(u32),
    Automatic,
}

impl Game<'_> {
    /// The value of a line of `game.ltx`, empty if it has none
    pub(super) fn game_line(&self, section: &[u8], key: &[u8]) -> Option<&[u8]> {
        value(self.game, section, key).map(|v| v.unwrap_or(b""))
    }

    /// The sections of the levels in `game.ltx`
    pub(super) fn level_sections(&self) -> impl Iterator<Item = &[u8]> {
        let levels = self.game.section(b"levels");
        levels.map_or(&[][..], |s| s.lines()).iter().map(|l| l.first.text())
    }

    /// The first section for a level
    fn section_of(&self, level: &[u8]) -> Option<&[u8]> {
        if level.is_empty() {
            return None;
        }
        self.level_sections().find(|s| self.game_line(s, b"name") == Some(level))
    }

    fn id_of(&self, section: &[u8]) -> Listed {
        match self.game_line(section, b"id") {
            None => Listed::Missing,
            Some(b"auto") => Listed::Automatic,
            Some(id) => Listed::Number(num::atoi(id) as u32),
        }
    }

    /// Numbers for the levels of `game.ltx` with `id = auto` that the game does not have. All numbers that are named
    /// there count as taken, whether the level is installed or not. By name, each takes the highest that is free.
    fn automatic_ids(&self, base: &Map) -> BTreeMap<Vec<u8>, u32> {
        let mut taken = [false; 256];
        taken[0] = true;
        for level in base.levels() {
            taken[level.id as usize] = true;
        }
        let mut wanted: Vec<&[u8]> = Vec::new();
        for section in self.level_sections() {
            let Some(name) = self.game_line(section, b"name").filter(|n| !n.is_empty()) else { continue };
            if self.section_of(name) != Some(section) {
                continue;
            }
            match self.id_of(section) {
                Listed::Number(id) if id < NO_LEVEL => taken[id as usize] = true,
                Listed::Automatic if base.level(name).is_none() => wanted.push(name),
                _ => {}
            }
        }
        wanted.sort();
        let mut next = NO_LEVEL - 1;
        let mut ids = BTreeMap::new();
        for name in wanted {
            next = free_level_id(&taken, next);
            if next == 0 {
                self.say(&format!("! [spawn_overlays] game.ltx: level '{}' has id = auto but no level id is left", show(name)));
                continue;
            }
            taken[next as usize] = true;
            ids.insert(name.to_owned(), next);
            self.say(&format!("* [spawn_overlays] game.ltx: level '{}' id = auto -> {next}", show(name)));
        }
        ids
    }
}

/// The number and the version of the map of a level that is installed
fn installed_level(name: &[u8]) -> Option<(Guid, u32)> {
    let map = open_level_map(name)?;
    let head = map.get(..MAP_HEADER)?;
    let long = |at: usize| u64::from_le_bytes(std::array::from_fn(|i| head[at + i]));
    Some(([long(MAP_GUID), long(MAP_GUID + 8)], long(0) as u32))
}

/// What is counted while objects and paths of a pack are taken in
#[derive(Clone, Copy)]
pub(super) enum Count {
    Objects,
    /// The game has them already
    Present,
    /// They cannot be used
    Skipped,
    /// On a level that another pack has built anew
    RecordsElsewhere,
    PathsElsewhere,
    Paths,
    /// Points of paths that are not on the map for characters
    PointsOffMap,
    // ---- counted here ----
    /// On a level that is not installed
    RecordsNoLevel,
    PathsNoLevel,
    /// On a level that `level_cut` names
    RecordsCut,
    PathsCut,
}
const COUNTS: usize = 11;

/// An object that looks like one of the game's that the pack has renamed or moved
#[derive(Clone, Copy)]
pub(super) struct Drift {
    pub(super) added: u16,
    pub(super) base: u16,
    pub(super) distance: f32,
    pub(super) moved: bool,
}

struct Level {
    own: whole_map::Level,
    /// Its number in the graph of the game, once that is complete
    there: Option<u32>,
}

impl Level {
    fn name(&self) -> &[u8] {
        self.own.name.to_bytes()
    }
}

/// What a pack holds, whose vertices these are, and what became of it
#[derive(Default)]
pub(super) struct Pack {
    /// Its file, which is open as long as this is
    pub(super) opened: Option<Opened>,
    pub(super) name: Vec<u8>,
    guid: Guid,
    levels: Vec<Level>,
    /// The level of each vertex of its graph
    level_of: Vec<u8>,
    /// Each vertex in the graph of the game, if its level came from here
    map: Vec<u32>,
    /// Levels that were added: the number here and there
    appended: Vec<(u32, u32)>,
    /// Levels of the game that were built anew from here, and of which of them objects and paths come from here too
    substituted: Vec<u32>,
    objects_of: Vec<u32>,
    paths_of: Vec<u32>,
    missing_levels: u32,
    edges: u32,
    counts: [u32; COUNTS],
    drift: Vec<Drift>,
    /// The saved game was made with this one as the game's own file.
    legacy: bool,
    legacy_vertices: Vec<u16>,
    legacy_spawns: Vec<u16>,
}

/// Where a vertex of a pack is in the graph of the game
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Place<'a> {
    /// The pack's graph has no such vertex.
    Outside,
    /// Its level is not among those of the pack.
    Unknown,
    /// Its level is not in the graph of the game.
    NoLevel(&'a [u8]),
    /// Exactly here
    Exact(u32),
    /// At the nearest vertex of this level
    Near(u32, &'a [u8]),
}

impl Pack {
    /// Or why not
    fn open(name: &[u8]) -> Result<Self, String> {
        let file = open_spawn(name).ok_or("cannot open")?;
        let mut all = Reader::new(&file).map_err(|_| "cannot open")?;
        let head = all.open_chunk(0).ok().flatten().ok_or("not a spawn file (no header chunk), skipped")?;
        let number = |at: usize| Some(u32::from_le_bytes(head.data().get(at..at + 4)?.try_into().ok()?));
        let [version, a, b, c, d] = [0, 4, 8, 12, 16].map(|at| number(at).unwrap_or(0));
        drop(head);
        if !whole_map::is_readable(version) {
            return Err(format!("spawn version {} is not readable, skipped", version as i32));
        }
        let opened = Opened::new(file).ok_or("no game graph of a readable version, skipped")?;
        let long = |low, high| u64::from(low) | u64::from(high) << 32;
        let levels = opened.map.levels().iter().map(|l| Level { own: l.clone(), there: None }).collect();
        let level_of: Vec<u8> = opened.map.graph().vertices().iter().map(|v| v.level_id()).collect();
        let map = no_ids(&opened.map);
        Ok(Pack { name: name.into(), guid: [long(a, b), long(c, d)], levels, level_of, map, opened: Some(opened), ..Pack::default() })
    }

    fn level(&self, vertex: u32) -> Option<&Level> {
        let id = *self.level_of.get(vertex as usize)?;
        self.levels.iter().find(|l| l.own.id == id)
    }

    /// On which level of the game a vertex is
    fn level_there(&self, vertex: u32) -> Option<u32> {
        self.level(vertex)?.there
    }

    fn mapped(&self, vertex: u32) -> Option<u32> {
        self.map.get(vertex as usize).copied().filter(|v| *v != NONE)
    }

    pub(super) fn place(&self, vertex: u32) -> Place<'_> {
        match (self.mapped(vertex), self.level(vertex)) {
            (Some(there), _) => Place::Exact(there),
            _ if vertex as usize >= self.map.len() => Place::Outside,
            (_, None) => Place::Unknown,
            (_, Some(own)) => own.there.map_or(Place::NoLevel(own.name()), |level| Place::Near(level, own.name())),
        }
    }

    /// The level of the game on which an object of this vertex may already be: none if the level came from here
    pub(super) fn level_known(&self, vertex: u32) -> Option<u32> {
        let own = u32::from(*self.level_of.get(vertex as usize)?);
        if self.appended.iter().any(|a| a.0 == own) {
            None
        } else {
            self.level_there(vertex)
        }
    }

    pub(super) fn has_added(&self, level: u32) -> bool {
        self.appended.iter().any(|a| a.1 == level)
    }
    pub(super) fn adds(&self) -> bool {
        !self.appended.is_empty()
    }
    /// Whether it has built this level anew and brings its objects
    pub(super) fn brings_objects_of(&self, level: u32) -> bool {
        self.objects_of.contains(&level)
    }
    pub(super) fn drifted(&mut self, drift: Drift) {
        self.drift.push(drift);
    }
    pub(super) fn drifts(&self) -> &[Drift] {
        &self.drift
    }
    pub(super) fn tally(&mut self, what: Count, more: u32) {
        self.counts[what as usize] += more;
    }

    fn count(&self, what: Count) -> u32 {
        self.counts[what as usize]
    }

    /// What the log says at the end. Returns whether it changes levels, and with them which saved games fit
    fn summary(&self, say: impl Fn(String)) -> bool {
        let name = show(&self.name);
        let [cut, cut_paths, elsewhere, elsewhere_paths, no_level, no_level_paths, objects, paths] = [
            Count::RecordsCut,
            Count::PathsCut,
            Count::RecordsElsewhere,
            Count::PathsElsewhere,
            Count::RecordsNoLevel,
            Count::PathsNoLevel,
            Count::Objects,
            Count::Paths,
        ]
        .map(|c| self.count(c));
        let changes_levels = !self.appended.is_empty() || !self.substituted.is_empty();
        if cut + cut_paths != 0 {
            say(format!("* [spawn_overlays] pack {name}: {cut} records and {cut_paths} paths on or into [level_cut] levels skipped"));
        }
        if elsewhere + elsewhere_paths != 0 {
            say(format!(
                "* [spawn_overlays] pack {name}: {elsewhere} records and {elsewhere_paths} paths on or into levels rebuilt by another pack skipped"
            ));
        }
        if !changes_levels && objects + paths == 0 {
            if self.missing_levels + no_level + no_level_paths != 0 {
                say(format!(
                    "- [spawn_overlays] pack {name}: {} levels not installed or cut, {no_level} records and {no_level_paths} paths on missing levels skipped",
                    self.missing_levels
                ));
            } else if cut + cut_paths + elsewhere + elsewhere_paths == 0 {
                say(format!("* [spawn_overlays] pack {name}: nothing new, ignored"));
            }
            return false;
        }
        say(format!(
            "* [spawn_overlays] pack {name}: +{} levels, {} rebuilt, +{} edges, +{objects} objects ({} in base, {} refused, {no_level} on levels not installed), +{paths} paths ({} points off the AI map kept){}",
            self.appended.len(), self.substituted.len(), self.edges, self.count(Count::Present), self.count(Count::Skipped),
            self.count(Count::PointsOffMap),
            if changes_levels { "" } else { " (save-compatible, does not change the spawn GUID)" }
        ));
        changes_levels
    }

    /// Changes the number of the game's file, by which a saved game knows whether it fits
    fn mark(&self, guid: &mut Guid) {
        let own = self.guid.map(u64::to_le_bytes).concat();
        let name_hash = crc(&self.name, 0);
        let mut hash = crc(&own, name_hash);
        let level = |id| self.levels.iter().find(|l| u32::from(l.own.id) == id);
        // a number that is not the pack's own counts, so that a saved game does not fit once it is changed
        for &(own, there) in self.appended.iter().filter(|a| a.0 != a.1) {
            hash = crc(level(own).map_or(b"", Level::name), hash);
            hash = crc(&[there as u8], hash);
        }
        if self.missing_levels != 0 {
            for &(own, _) in &self.appended {
                hash = crc(&level(own).map_or([0; 2], |l| l.own.guid).map(u64::to_le_bytes).concat(), hash);
            }
        }
        guid[0] ^= u64::from(name_hash) << 32 | u64::from(hash);
        guid[1] ^= u64::from(hash) << 32 | u64::from(crc(&own, !name_hash));
    }
}

#[derive(Default)]
pub(super) struct Packs {
    pub(super) packs: Vec<Pack>,
    /// Names in `level_cut`
    cut: Vec<Vec<u8>>,
}

impl Packs {
    /// Opens all but the file of the game itself.
    pub(super) fn open(game: &Game, base_name: &[u8]) -> Self {
        let base_file = [base_name, b".spawn"].concat().to_ascii_lowercase();
        let mut packs = Packs::default();
        for name in spawn_files(b"*.spawn") {
            if name.contains(&b'\\') || name == base_file {
                continue;
            }
            match Pack::open(&name) {
                Ok(pack) => {
                    let (levels, vertices) = (pack.levels.len(), pack.level_of.len());
                    game.say(&format!("* [spawn_overlays] pack {}: {levels} levels, {vertices} vertices", show(&name)));
                    packs.packs.push(pack);
                }
                Err(why) => game.say(&format!("! [spawn_overlays] pack {}: {why}", show(&name))),
            }
        }
        packs
    }

    pub(super) fn is_empty(&self) -> bool {
        self.packs.is_empty()
    }

    /// Whether a pack has the level, whatever becomes of it
    pub(super) fn carry(&self, level: &[u8]) -> bool {
        self.packs.iter().any(|p| p.levels.iter().any(|l| l.name() == level))
    }

    fn is_cut(&self, level: &[u8]) -> bool {
        self.cut.iter().any(|c| c == level)
    }

    /// Has another pack brought the objects, or the paths, of this level of the game?
    fn by_others(&self, pack: usize, paths: bool, level: Option<u32>) -> bool {
        let of = |p: &Pack| level.is_some_and(|l| if paths { &p.paths_of } else { &p.objects_of }.contains(&l));
        self.packs.iter().enumerate().any(|(i, p)| i != pack && of(p))
    }

    /// Is the vertex on a level whose objects, or paths, come from another pack?
    pub(super) fn elsewhere(&self, pack: usize, paths: bool, vertex: u32) -> bool {
        self.by_others(pack, paths, self.packs[pack].level_there(vertex))
    }

    /// A level changer that has nothing to do with the levels of its own pack, but with those of another. `vertex` is
    /// the pack's, `to` the level of the game it leads to.
    pub(super) fn foreign_changer(&self, pack: usize, vertex: u32, to: Option<u32>) -> bool {
        let own = &self.packs[pack];
        let leads_here = |l: u32| own.has_added(l) || own.substituted.contains(&l);
        if own.mapped(vertex).is_some() || to.is_some_and(leads_here) {
            return false;
        }
        self.elsewhere(pack, false, vertex) || self.by_others(pack, false, to)
    }

    /// Counts an object or a path whose level the game does not have. True if that is so because `level_cut` names it
    pub(super) fn no_level(&mut self, pack: usize, path: bool, level: &[u8]) -> bool {
        let cut = self.is_cut(level);
        let what = match (path, cut) {
            (false, false) => Count::RecordsNoLevel,
            (false, true) => Count::RecordsCut,
            (true, false) => Count::PathsNoLevel,
            (true, true) => Count::PathsCut,
        };
        self.packs[pack].tally(what, 1);
        cut
    }

    /// The graph is complete: under which number each level of the packs is in it
    pub(super) fn find_levels(&mut self, graph: &Map) {
        for level in self.packs.iter_mut().flat_map(|pack| &mut pack.levels) {
            level.there = level_id(graph, level.name()).filter(|id| *id != NO_LEVEL);
        }
    }

    /// The levels that were built anew and whose objects come from the pack, or `kept`: are still the game's
    pub(super) fn rebuilt(&self, kept: bool) -> Vec<u32> {
        self.packs
            .iter()
            .flat_map(|p| if kept { p.substituted.iter().copied().filter(|l| !p.objects_of.contains(l)).collect() } else { p.objects_of.clone() })
            .collect()
    }
    /// Those of one pack that were built anew, and whether the paths come from it too
    pub(super) fn substituted(&self, pack: usize) -> Vec<(u32, bool)> {
        let pack = &self.packs[pack];
        pack.substituted.iter().map(|l| (*l, pack.paths_of.contains(l))).collect()
    }

    /// Adds the levels. Returns how many levels are new or built anew
    pub(super) fn append(&mut self, game: &Game, assembly: &mut Assembly, base: &Map, tolerance: f32, cut: Vec<Vec<u8>>) -> u32 {
        self.cut = cut;
        let ids = game.automatic_ids(base);
        let mut changed = 0;
        for number in 0..self.packs.len() {
            let mut pack = std::mem::take(&mut self.packs[number]);
            if let Some(opened) = pack.opened.take() {
                changed += self.append_pack(&Merging { game, from: &opened.map, ids: &ids, tolerance }, assembly, &opened, &mut pack);
                pack.opened = Some(opened);
            }
            self.packs[number] = pack;
        }
        changed
    }

    fn append_pack(&self, with: &Merging, assembly: &mut Assembly, opened: &Opened, pack: &mut Pack) -> u32 {
        let Merging { game, from, tolerance, .. } = *with;
        let file = show(&pack.name);
        let say = |mark: char, text: String| game.say(&format!("{mark} [spawn_overlays] pack {file}: {text}"));
        let mut found: Option<Content> = None;
        for Level { own, .. } in &pack.levels {
            let level = own.name.to_bytes();
            let name = show(level);
            let there = assembly.there(level).map(|l| (l.id, l.guid));
            let same = there.is_some_and(|t| t.1 == own.guid);
            let is_cut = !same && self.is_cut(level);
            let ask = !same && (there.is_some() || !is_cut);
            let installed = if ask { installed_level(level) } else { None };
            let version = installed.map_or(0, |(_, version)| version);
            let ours = installed.is_some_and(|(guid, _)| guid == own.guid);
            let fate = pack_level(there.is_some(), same, is_cut, installed.is_some(), LOADABLE.contains(&version), ours);
            match (fate, there) {
                (PackLevel::Same, Some((there, _))) => {
                    let (nodes, merged) = (nodes(from, own.id), assembly.nodes(there));
                    if nodes != 0 && merged != 0 && nodes != merged {
                        say('!', format!(
                            "level '{name}' differs from the one already merged ({nodes} AI nodes, {merged} merged) but has the same GUID, so it was not picked"
                        ));
                    }
                    continue;
                }
                (PackLevel::Kept, _) => continue,
                (PackLevel::CutKept, _) => {
                    say('*', format!("level '{name}' is in [level_cut], not rebuilt"));
                    continue;
                }
                (PackLevel::Rebuild, _) => {
                    let (id, new) = match assembly.rebuild(from, own, &mut pack.map) {
                        Ok(new) => new,
                        Err(why) => {
                            say(
                                '!',
                                format!(
                                    "level '{name}' matches the installed level.ai but the graph's build does not; cannot substitute: {}",
                                    cut(why)
                                ),
                            );
                            continue;
                        }
                    };
                    pack.substituted.push(u32::from(id));
                    let content = found.get_or_insert_with(|| content(opened));
                    let objects = content.unplaced != 0 || content.records[own.id as usize];
                    let paths = content.paths[own.id as usize];
                    if objects {
                        pack.objects_of.push(u32::from(id));
                    }
                    if paths {
                        pack.paths_of.push(u32::from(id));
                    }
                    let some = |count: u32, text: String| if count != 0 { text } else { String::new() };
                    let source = |pack| if pack { "from the pack" } else { "of the base kept" };
                    say('*', format!(
                        "level '{name}' (id {}) rebuilt from the pack to match the installed level.ai: {} vertex ids reused{}{}; objects {}{}, paths {}",
                        u32::from(id), new.reused, some(new.added, format!(", +{} added", new.added)),
                        some(new.placeholders, format!(", {} placeholders", new.placeholders)), source(objects),
                        some(content.unplaced, format!(" ({} records whose level cannot be read)", content.unplaced)), source(paths)
                    ));
                    continue;
                }
                (PackLevel::Add, _) => match add_level(with, assembly, own, &mut pack.map) {
                    Ok((id, text)) => {
                        pack.appended.push((own.id.into(), id));
                        say('*', text);
                        continue;
                    }
                    Err(text) => say('!', text),
                },
                (PackLevel::Cut, _) => say('*', format!("level '{name}' is in [level_cut], not added")),
                (PackLevel::BadVersion, _) => {
                    say('!', format!("level '{name}' has a version {version} level.ai, which this engine cannot load, skipped"))
                }
                (PackLevel::OtherBuild, _) => say('!', format!("level '{name}' is another build than the installed level.ai, skipped")),
                _ if game.section_of(level).is_some() => {
                    say('!', format!("level '{name}' is listed in game.ltx [levels] but levels\\{name}\\level.ai is missing, skipped"))
                }
                _ => say('-', format!("level '{name}' is not installed (no [levelNN] in game.ltx [levels], no levels\\{name}\\level.ai), skipped")),
            }
            pack.missing_levels += 1;
        }

        let changed = (pack.appended.len() + pack.substituted.len()) as u32;
        if changed != 0 {
            let Appended { added, no_level, unresolved } = assembly.edges(from, &pack.map, tolerance);
            pack.edges = added;
            if no_level != 0 {
                say('-', format!("{no_level} edges lead to levels not installed, skipped"));
            }
            if unresolved != 0 {
                say('!', format!("{unresolved} edges could not be resolved (no vertex within {tolerance:.1} m)"));
            }
        }
        changed
    }

    /// Says in the log what became of the packs, and changes the number of the game's file for each that changes levels.
    pub(super) fn finish(&self, game: &Game, guid: &mut Guid) {
        for pack in &self.packs {
            if pack.summary(|text| game.say(&text)) {
                pack.mark(guid);
            }
        }
    }
}

/// What is at hand while the levels of a pack are added
struct Merging<'a> {
    game: &'a Game<'a>,
    from: &'a Map,
    /// Numbers for levels with `id = auto`
    ids: &'a BTreeMap<Vec<u8>, u32>,
    tolerance: f32,
}

/// A level that the game does not have: the number it gets, or why not, and what the log says
fn add_level(with: &Merging, assembly: &mut Assembly, own: &whole_map::Level, map: &mut [u32]) -> Result<(u32, String), String> {
    let Merging { game, from, ids, .. } = *with;
    let level = own.name.to_bytes();
    let name = show(level);
    let Some(section) = game.section_of(level) else {
        return Err(format!("level '{name}' has no [levelNN] section in game.ltx [levels], skipped"));
    };
    let listed = game.id_of(section);
    let (id, source) = match listed {
        Listed::Missing => return Err(format!("level '{name}' has no id in its game.ltx [levelNN] section, skipped")),
        Listed::Automatic => match ids.get(level) {
            Some(id) => (*id, "auto"),
            None => return Err(format!("level '{name}' has id = auto in game.ltx and no level id is left, skipped")),
        },
        Listed::Number(id) if id == 0 || id >= NO_LEVEL => {
            return Err(format!("level '{name}' has id {} in game.ltx, outside 1..{}, skipped", id as i32, NO_LEVEL - 1));
        }
        Listed::Number(id) => (id, "from game.ltx"),
    };
    let offset = game.game_line(section, b"offset").map_or(own.offset, |line| {
        let mut v = [0.0; 3];
        num::scan_floats(line, &mut v);
        Vec3::new(v[0], v[1], v[2])
    });
    let before = assembly.vertices();
    assembly.append(from, own, id as u8, offset, map).map_err(|why| format!("level '{name}' (id {id} {source}): {}, skipped", cut(why)))?;
    let more = assembly.vertices().wrapping_sub(before);
    let at = format!("+{more} vertices at [{:.1},{:.1},{:.1}]", offset.x, offset.y, offset.z);
    Ok((
        id,
        if id != u32::from(own.id) {
            format!("level '{name}' id {id} {source} ({} in the pack) {at}", own.id)
        } else {
            format!("level '{name}' (id {id}) {at}")
        },
    ))
}

// ---- a saved game that was made with a pack as the game's own file ----

impl Packs {
    /// The saved game was made with the file of this number.
    pub(super) fn saved_with(&mut self, game: &Game, guid: Guid) {
        if let Some(pack) = self.packs.iter_mut().find(|pack| pack.guid == guid) {
            pack.legacy = true;
            game.say(&format!(
                "* [spawn_overlays] pack {}: the saved game was made with this all.spawn as the base spawn, its ids will be translated",
                show(&pack.name)
            ));
        }
    }

    /// The tables for the saved game, vertices and objects. `None` if there are none, and the log says why
    pub(super) fn saved_tables(&self, game: &Game) -> Option<(&[u16], &[u16])> {
        let pack = self.packs.iter().find(|pack| pack.legacy)?;
        let name = show(&pack.name);
        if pack.missing_levels != 0 {
            let missing = pack.missing_levels;
            game.say(&format!("! [spawn_overlays] pack {name}: {missing} of its levels are not in the graph, the saved game cannot be translated"));
            return None;
        }
        if pack.legacy_vertices.is_empty() {
            game.say(&format!("! [spawn_overlays] pack {name}: has no spawn records, the saved game cannot be translated"));
            return None;
        }
        Some((&pack.legacy_vertices, &pack.legacy_spawns))
    }
}

impl Pack {
    /// If the saved game was made with this one, finds a place for each of its vertices, and makes room for `spawns`
    /// numbers of objects.
    pub(super) fn begin_saved(&mut self, game: &Game, graph: &Map, spawns: u32) {
        let Some(opened) = self.opened.as_ref().filter(|_| self.legacy) else { return };
        let own_graph = opened.map.graph();
        let (mut moved, mut missing) = (0, 0);
        let vertices: Vec<u16> = (0..self.level_of.len() as u32)
            .map(|own| {
                if let Some(there) = self.mapped(own) {
                    return there as u16;
                }
                let found = self.level_there(own).and_then(|level| graph.nearest(level, own_graph.vertex(own).level_point));
                missing += found.is_none() as u32;
                moved += found.is_some_and(|(.., distance)| distance > 0.0) as u32;
                found.map_or(NO_ID, |(there, ..)| there as u16)
            })
            .collect();
        game.say(&format!(
            "* [spawn_overlays] pack {}: legacy save: {} vertices mapped, {moved} to the nearest vertex of another build, {missing} without a level",
            show(&self.name),
            vertices.len() as u32 - missing
        ));
        self.legacy_vertices = vertices;
        self.legacy_spawns = vec![NO_ID; spawns as usize];
    }

    /// The object with this number in the pack has that one in the game. Without a saved game of the pack nothing happens.
    pub(super) fn saved_object(&mut self, own: u32, there: u16) {
        if let Some(at) = self.legacy_spawns.get_mut(own as usize) {
            *at = there;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(there: Option<u32>) -> Pack {
        let level = |id: u8, name: &str, there| Level {
            own: whole_map::Level { id, name: std::ffi::CString::new(name).unwrap(), section: c"".into(), guid: [id.into(), 1], offset: Vec3::ZERO },
            there,
        };
        Pack {
            name: "a.spawn".into(),
            levels: vec![level(1, "one", Some(1)), level(2, "two", there)],
            level_of: vec![1, 2, 3],
            map: vec![NONE, NONE, NONE],
            ..Pack::default()
        }
    }

    #[test]
    fn where_a_vertex_is() {
        let mut p = pack(None);
        assert_eq!([0, 1, 2, 3].map(|v| p.place(v)), [Place::Near(1, b"one"), Place::NoLevel(b"two"), Place::Unknown, Place::Outside]);
        p.levels[1].there = Some(9);
        p.map[1] = 77;
        p.appended.push((2, 9));
        assert_eq!(p.place(1), Place::Exact(77));
        assert_eq!([0, 1, 2, 3].map(|v| p.level_known(v)), [Some(1), None, None, None]);
    }

    #[test]
    fn a_changer_between_levels_of_another_pack() {
        let mut p = Packs { packs: vec![pack(Some(9)), pack(Some(9))], cut: vec!["two".into()] };
        p.packs[1].objects_of.push(9);
        assert!(p.foreign_changer(0, 1, None) && p.foreign_changer(0, 0, Some(9)));
        assert!(!p.foreign_changer(1, 1, Some(9)) && !p.foreign_changer(0, 0, Some(1)));
        p.packs[0].substituted.push(1);
        assert!(!p.foreign_changer(0, 1, Some(1)));
        assert!(p.no_level(0, true, b"two"));
        assert_eq!(p.packs[0].count(Count::PathsCut), 1);
    }

    #[test]
    fn only_new_levels_change_the_number() {
        let mut p = pack(None);
        let told = std::cell::RefCell::new(Vec::new());
        let say = |text: String| told.borrow_mut().push(text);
        assert!(!p.summary(say));
        p.counts[Count::Objects as usize] = 2;
        assert!(!p.summary(say));
        p.appended.push((2, 2));
        assert!(p.summary(say));
        let told = told.into_inner();
        assert!(told[0].ends_with("nothing new, ignored") && told[1].contains("+2 objects") && told[1].contains("save-compatible"));
        let number = |p: &Pack| {
            let mut g = [0; 2];
            p.mark(&mut g);
            g
        };
        let before = number(&p);
        p.appended[0].1 = 3;
        assert_ne!(number(&p), before);
    }
}
