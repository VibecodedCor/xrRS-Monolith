//! What happens to a new game in which order, and the sections of `spawn_overlays.ltx`.

use super::assembly::Assembly;
use super::host::{cut, level_id, name_of, place, show, value, Game, Guid, Spawns, Thing, ACTOR, ALIFE, CHANGER, SMART_COVER};
use super::lines::{source_of, value_of, Edit};
use super::packs::Packs;
use super::records::{relocate, resolve_destination, GamePaths, Objects, Refused};
use super::rules::{box_reach, floats, is_on, is_switch, reach, section_is, vector, POSITION_LIMIT};
use super::templates::{Id, Templates, NO_STORY};
use crate::configs::{Item, Sect};
use crate::math::{Vec3, EPS_L};
use crate::navigation::paths::Paths;
use crate::navigation::whole_map::Map;
use crate::num;

const LINKS: &[u8] = b"graph_links";
const UNLINKS: &[u8] = b"graph_unlinks";
const REMOVE: &[u8] = b"spawn_remove";
const REPLACE: &[u8] = b"spawn_replace";
const PATCH: &[u8] = b"spawn_patch@";
const ADD: &[u8] = b"spawn_add@";
const DEFAULT_LINK_TOLERANCE: f32 = 2.0;
/// Names of sections with as many characters or more cannot be looked up.
const NAME_LIMIT: usize = 256;

/// `CSpawnOverlays`: what is kept while one game is loaded
pub struct Overlays {
    /// Levels are moved to where `game.ltx` has them.
    sync_offsets: bool,
    /// How far from the place that a line names a vertex may be
    link_tolerance: f32,
    packs: Packs,
    /// Levels of `[level_cut]` that the graph has
    cut_levels: Vec<u32>,
}

// ---- lines ----

impl Game<'_> {
    /// A section of `spawn_overlays.ltx`
    fn section(&self, name: &[u8]) -> Option<&Sect> {
        self.overlay.as_ref()?.section(name)
    }

    fn lines(&self, section: &[u8]) -> &[Item] {
        self.section(section).map_or(&[], |s| s.lines())
    }

    fn skip(&self, section: &[u8], line: &Item, reason: &str) {
        let (source, section, key) = (show(source_of(Some(line))), show(section), show(line.first.text()));
        self.say(&format!("! [spawn_overlays] {source} [{section}] {key}: {reason}"));
    }

    /// True for sections that cannot be looked up, which the log says
    fn too_long(&self, section: &Sect) -> bool {
        let name = section.name.text();
        if name.len() < NAME_LIMIT {
            return false;
        }
        let source = section.lines().first().filter(|l| !l.filename.text().is_empty());
        self.say(&format!(
            "! [spawn_overlays] {} [{}...]: the section name has 256 characters or more, skipped",
            show(source_of(source)),
            show(&name[..64])
        ));
        true
    }

    /// `name` and `name@anything`, if there are lines in it
    fn matching(&self, name: &[u8]) -> Vec<&Sect> {
        let all = self.overlay.as_ref().map_or(&[][..], |o| o.sections());
        all.iter().filter(|s| section_is(s.name.text(), name) && !s.lines().is_empty() && !self.too_long(s)).collect()
    }

    /// Sections with this in front of a name, and the name
    fn named(&self, prefix: &'static [u8]) -> impl Iterator<Item = (&Sect, &[u8])> {
        let all = self.overlay.as_ref().map_or(&[][..], |o| o.sections());
        all.iter().filter_map(move |s| Some((s, s.name.text().strip_prefix(prefix)?))).filter(|(s, _)| !self.too_long(s))
    }

    /// A line of `[settings]`
    fn setting(&self, key: &[u8]) -> Option<(&Item, &[u8])> {
        let line = self.section(b"settings")?.line(key)?;
        let value = value_of(line).filter(|v| !v.is_empty());
        if value.is_none() {
            self.skip(b"settings", line, "empty value, kept the default");
        }
        Some((line, value?))
    }

    /// The names of the levels in `game.ltx`, each once
    fn listed_levels(&self) -> Vec<&[u8]> {
        let mut all: Vec<&[u8]> = Vec::new();
        for name in self.level_sections().filter_map(|s| self.game_line(s, b"name")) {
            if !name.is_empty() && !all.contains(&name) {
                all.push(name);
            }
        }
        all
    }

    /// The names of the levels in play, which are those of `game.ltx` without those of `[level_cut]`, sorted
    pub(crate) fn levels_in_play(&self) -> Vec<&[u8]> {
        let mut names = self.listed_levels();
        let mut cut = 0;
        for line in self.lines(b"level_cut") {
            if let Some(at) = names.iter().position(|n| *n == line.first.text()) {
                names.remove(at);
                cut += 1;
            }
        }
        names.sort();
        self.say(&format!("* [spawn_overlays] level list: {} levels ({cut} cut)", names.len()));
        names
    }
}

// ---- the graph ----

/// `game.ltx` says which levels there are; the game's file and the packs must agree with it.
fn check_levels(game: &Game, base: &Map, packs: &Packs) {
    let listed = game.listed_levels();
    for level in base.levels().iter().filter(|l| !listed.contains(&l.name.to_bytes())) {
        let name = show(level.name.to_bytes());
        game.say(&format!("! [spawn_overlays] game.ltx: level '{name}' is in the base spawn but has no [levelNN] section under [levels]"));
    }
    for name in listed.into_iter().filter(|n| base.level(n).is_none() && !packs.carry(n)) {
        let name = show(name);
        game.say(&format!(
            "! [spawn_overlays] game.ltx: level '{name}' is listed under [levels] but neither the base spawn nor any pack provides it"
        ));
    }
}

/// Levels that `game.ltx` has somewhere else than the graph: their numbers, and where they are there
fn moved_levels(game: &Game, base: &Map) -> Vec<(u32, Vec3)> {
    let mut moved = Vec::new();
    for section in game.level_sections() {
        let (Some(name), Some(offset)) = (game.game_line(section, b"name"), game.game_line(section, b"offset")) else { continue };
        let Some(level) = base.levels().iter().find(|l| !name.is_empty() && l.name.to_bytes() == name) else { continue };
        let mut v = [0.0; 3];
        num::scan_floats(offset, &mut v);
        let offset = Vec3::new(v[0], v[1], v[2]);
        if !offset.similar(level.offset, EPS_L) {
            moved.push((level.id.into(), offset));
        }
    }
    moved
}

impl Overlays {
    pub(crate) fn new(game: &Game, base_name: &[u8]) -> Self {
        let mut sync_offsets = true;
        if let Some((line, value)) = game.setting(b"sync_level_offsets") {
            if is_switch(value) {
                sync_offsets = is_on(value);
            } else {
                game.skip(b"settings", line, "must be true, false, yes, no, on, off, 1 or 0; ignored");
            }
        }
        let mut link_tolerance = DEFAULT_LINK_TOLERANCE;
        if let Some((line, value)) = game.setting(b"link_tolerance") {
            let mut v = [0.0];
            if floats(value, POSITION_LIMIT, &mut v) && v[0] >= 0.0 {
                link_tolerance = v[0];
            } else {
                game.skip(b"settings", line, "must be a distance from 0 to 100000, kept the default");
            }
        }
        Overlays { sync_offsets, link_tolerance, packs: Packs::open(game, base_name), cut_levels: Vec::new() }
    }

    /// Adds the levels of packs, moves levels to where `game.ltx` has them, adds and cuts ways between levels, and cuts
    /// off those of `[level_cut]`. The new map, or `None` if nothing has changed. It needs what `base` lies in.
    pub(crate) fn apply_graph(&mut self, game: &Game, base: &Map) -> Option<Box<Map>> {
        check_levels(game, base, &self.packs);
        let moved = if self.sync_offsets { moved_levels(game, base) } else { Vec::new() };
        let (links, unlinks) = (game.matching(LINKS), game.matching(UNLINKS));
        let cuts = game.lines(b"level_cut");
        if moved.is_empty() && links.is_empty() && unlinks.is_empty() && self.packs.is_empty() && cuts.is_empty() {
            return None;
        }

        let mut assembly = Assembly::new(base);
        // Before the packs: this changes the lengths of the ways of a level, and those of packs are right already.
        let mut offsets: Vec<(u32, Vec3)> = base.levels().iter().map(|l| (l.id.into(), l.offset)).collect();
        for (level, to) in &moved {
            let Some((_, at)) = offsets.iter_mut().find(|(id, _)| id == level) else { continue };
            let edges = assembly.set_offset(*level as u8, *to);
            game.say(&format!(
                "* [spawn_overlays] level_offsets: {} moved {} -> {}, {edges} edges reweighted (game.ltx [levelNN] offset)",
                name_of(base, *level),
                place(*at),
                place(*to)
            ));
            *at = *to;
        }
        let cut_names = cuts.iter().map(|l| l.first.text().to_vec()).collect();
        let levels = self.packs.append(game, &mut assembly, base, self.link_tolerance, cut_names);
        let say = |text: &[u8]| game.say_bytes(text);
        let mut removed: u32 = unlinks.iter().map(|s| assembly.links(s, true, self.link_tolerance, &say)).sum();
        let added: u32 = links.iter().map(|s| assembly.links(s, false, self.link_tolerance, &say)).sum();
        for line in cuts {
            let (source, name) = (show(source_of(Some(line))), show(line.first.text()));
            let Some(there) = assembly.there(line.first.text()).map(|l| l.id) else {
                game.say(&format!("- [spawn_overlays] {source} [level_cut] {name}: not in the graph, nothing to cut"));
                continue;
            };
            if self.cut_levels.contains(&there.into()) {
                continue;
            }
            self.cut_levels.push(there.into());
            let count = assembly.isolate(there);
            removed += count;
            game.say(&format!("* [spawn_overlays] level_cut: {name} cut off, -{count} edges ({source})"));
        }
        if !assembly.dirty {
            return None;
        }
        game.say(&format!(
            "* [spawn_overlays] graph: +{levels} levels, {} levels moved, +{added} edges, -{removed} edges, {} vertices",
            moved.len(),
            assembly.vertices()
        ));
        assembly.build()
    }

    /// Changes the objects that a new game starts with. The first number of those that were added, which every later one
    /// is too
    pub(crate) fn apply_objects(&mut self, game: &Game, graph: &Map, spawns: Spawns) -> Id {
        let mut objects = Objects { game, graph, spawns, list: Templates::load(spawns) };
        let first_added = objects.list.next;
        let (rebuilt, kept) = (self.packs.rebuilt(false), self.packs.rebuilt(true));

        // Those of files and packs then come instead of these.
        let mut removed = objects.remove_listed(REPLACE);
        let retired = if rebuilt.is_empty() { Vec::new() } else { objects.retire(&rebuilt) };
        if !kept.is_empty() {
            objects.put_anew(&kept);
        }
        let mut added = objects.add_files();
        added += objects.add_packs(&mut self.packs);
        removed += objects.remove_listed(REMOVE);
        added += game.named(ADD).filter(|(section, name)| objects.add_new(section, name)).count() as u32;
        objects.report_retired(&rebuilt, &retired);
        removed += retired.len() as u32;
        let patched = game.named(PATCH).filter(|(section, name)| objects.patch(section, name)).count();
        if !self.cut_levels.is_empty() {
            removed += objects.cut_levels(&self.cut_levels);
        }
        objects.report_drift(&self.packs);
        objects.report_overlapping_changers();

        if removed != 0 || patched != 0 || added != 0 {
            let remaining = objects.list.all.len();
            game.say(&format!("* [spawn_overlays] objects: -{removed} templates, {patched} patched, +{added} added, {remaining} remaining"));
        }
        first_added
    }

    /// Adds the paths of files and packs whose names are new, and removes those of `[path_remove]` and on levels that
    /// are cut off.
    pub(crate) fn add_paths(&mut self, game: &Game, graph: &Map, storage: &mut Paths) {
        let mut paths = GamePaths { game, graph, storage };
        let added = paths.add_files();
        if added != 0 {
            game.say(&format!("* [spawn_overlays] paths: +{added} from spawns\\<level>\\*.game fragments"));
        }
        let added = paths.add_packs(&mut self.packs);
        if added != 0 {
            game.say(&format!("* [spawn_overlays] paths: +{added} from packs"));
        }
        let mut removed = 0;
        for line in game.lines(b"path_remove") {
            let name = line.first.text();
            if storage.find(name).is_none() {
                game.skip(b"path_remove", line, "no path with that name");
                continue;
            }
            game.say(&format!("* [spawn_overlays] path_remove: {} ({})", show(name), show(source_of(Some(line)))));
            storage.erase(name);
            removed += 1;
        }
        if removed != 0 {
            game.say(&format!("* [spawn_overlays] paths: -{removed} removed"));
        }
        for &level in &self.cut_levels {
            let count = storage.erase_level(graph, level, false);
            game.say(&format!("* [spawn_overlays] level_cut {}: -{count} paths", name_of(graph, level)));
        }
    }

    /// The number of the game's file, by which a saved game knows whether it fits, with the packs
    pub(crate) fn number(&self, game: &Game, guid: &mut Guid) {
        self.packs.finish(game, guid);
    }
    pub(crate) fn saved_with(&mut self, game: &Game, guid: Guid) {
        self.packs.saved_with(game, guid);
    }
    pub(crate) fn saved_tables(&self, game: &Game) -> Option<(&[u16], &[u16])> {
        self.packs.saved_tables(game)
    }
}

// ---- the objects ----

/// An object of the game that went because a pack has built its level anew
struct Retired {
    name: Vec<u8>,
    section: Vec<u8>,
    /// `story_id` of its `[story_object]`
    story_object: Vec<u8>,
    story: u32,
    spawn_story: u32,
    /// The level it stood on, or led to
    level: u32,
    changer: bool,
}

impl Objects<'_> {
    fn level_of(&self, thing: &Thing) -> Option<u32> {
        super::templates::level_of(thing, self.graph)
    }

    /// The level that a level changer leads to
    fn leads_to(&self, thing: &Thing) -> Option<u32> {
        if thing.look.is(CHANGER) {
            level_id(self.graph, thing.look.leads_to())
        } else {
            None
        }
    }

    fn remove(&mut self, id: Id) {
        self.list.remove(self.spawns, id);
    }

    /// Changes one that is in the list.
    fn change<R>(&mut self, id: Id, act: impl FnOnce(&Self, &mut Thing) -> R) -> R {
        let mut thing = *self.list.get(id);
        let result = act(self, &mut thing);
        self.game.put(&mut thing);
        if let Some(t) = self.list.all.get_mut(&id) {
            t.thing = thing;
        }
        result
    }

    fn story_object(&self, thing: &Thing) -> Vec<u8> {
        self.game.own_line(thing, b"story_object", b"story_id").unwrap_or_default()
    }

    /// `[spawn_remove]` and `[spawn_replace]`: a name, and a place if several have it. How many
    fn remove_listed(&mut self, section: &[u8]) -> u32 {
        let (game, mut removed) = (self.game, 0);
        for line in game.lines(section) {
            let at = value_of(line).and_then(vector);
            if at.is_none() && value_of(line).is_some() {
                game.skip(section, line, "match_position must be x, y, z, each within 100000");
                continue;
            }
            let id = match self.list.find(line.first.text(), at) {
                Ok(id) => id,
                Err(why) => {
                    game.skip(section, line, &cut(why));
                    continue;
                }
            };
            let look = &self.list.get(id).look;
            let (source, name, title) = (show(source_of(Some(line))), show(line.first.text()), show(section));
            if look.is(ALIFE) && look.spawn_story != NO_STORY {
                let story = look.spawn_story as i32;
                game.say(&format!(
                    "! [spawn_overlays] {source} [{title}] {name}: template has spawn_story_id {story}, scripts spawning it by story id will fail"
                ));
            }
            let of = show(look.section_name());
            game.say(&format!("* [spawn_overlays] {title}: {name} ({of}, spawn id {id}) ({source})"));
            self.remove(id);
            removed += 1;
        }
        removed
    }

    /// `[spawn_patch@name]`. Whether anything has changed
    fn patch(&mut self, section: &Sect, name: &[u8]) -> bool {
        let edit = Edit { section, game: self.game, graph: self.graph };
        // Not `map(vector) == Some(None)`: rustc 1.97 takes a line that is not there for a wrong one.
        let match_position = section.line(b"match_position").and_then(value_of);
        let at = match_position.and_then(vector);
        if match_position.is_some() && at.is_none() {
            edit.skip(b"match_position", "must be x, y, z, each within 100000; section skipped");
            return false;
        }
        let id = match self.list.find(name, at) {
            Ok(id) => id,
            Err(why) => {
                self.log_skip(edit.section_source(), section.name.text(), name, &cut(why));
                return false;
            }
        };
        let mut thing = *self.list.get(id);
        let changed = edit.patch(&mut thing, name, &mut self.list);
        self.change(id, |_, t| *t = thing);
        changed
    }

    fn log_skip(&self, source: &[u8], section: &[u8], key: &[u8], reason: &str) {
        self.game.say(&format!("! [spawn_overlays] {} [{}] {}: {reason}", show(source), show(section), show(key)));
    }

    /// `[spawn_add@name]`. Whether it was added
    fn add_new(&mut self, section: &Sect, name: &[u8]) -> bool {
        let (game, graph) = (self.game, self.graph);
        let edit = Edit { section, game, graph };
        let (source, title) = (edit.section_source(), section.name.text());
        if name.is_empty() {
            self.log_skip(source, title, b"", "the section needs an object name after spawn_add@, skipped");
            return false;
        }
        let Some((what, level_name, level, position)) = edit.what_and_where() else { return false };
        if self.is_there(name, level, position) {
            return false;
        }
        if let Some(&other) = self.list.named(name).first() {
            let other = self.list.get(other);
            let on = self.level_of(other).map_or("?".into(), |l| name_of(graph, l));
            let reason = format!("name already used by {} on {on} {}, skipped", show(other.look.name()), place(other.look.position));
            self.log_skip(source, title, name, &cut(reason));
            return false;
        }
        if value(game.system, what, b"class").is_none() {
            edit.skip(b"section", "not an object section of system.ltx, section skipped");
            return false;
        }
        let Some(mut thing) = game.make_new(what, name, position) else {
            edit.skip(b"section", "no server object for this class, section skipped");
            return false;
        };
        if !edit.add(&mut thing) {
            game.destroy(thing);
            return false;
        }
        if let Err(why) = self.add(&mut thing, level, &show(source)) {
            match why {
                Refused::NoLevel(to) => edit.no_level(b"dest_level", &to),
                Refused::Because(why) => self.log_skip(source, title, name, &why),
            }
            game.destroy(thing);
            return false;
        }
        let look = &thing.look;
        let detail = if look.is(CHANGER) {
            format!(" leads to {}({}) {}", show(look.leads_to()), look.dest_vertex, place(look.dest_position))
        } else if look.is(SMART_COVER) {
            format!(" as {}", show(look.description()))
        } else {
            String::new()
        };
        game.say(&format!(
            "* [spawn_overlays] spawn_add: {} ({}) on {}({}) {}{} ({})",
            show(name),
            show(what),
            show(level_name),
            look.vertex,
            place(position),
            cut(detail),
            show(source)
        ));
        true
    }

    /// Removes the objects on levels that `[level_cut]` names, and the level changers to them. How many
    fn cut_levels(&mut self, levels: &[u32]) -> u32 {
        let (game, graph) = (self.game, self.graph);
        let index = |level: Option<u32>| levels.iter().position(|l| Some(*l) == level);
        let mut counts = vec![[0_u32; 2]; levels.len()]; // of objects and level changers
        let mut doomed = Vec::new();
        for (&id, template) in &self.list.all {
            let thing = &template.thing;
            let (at, changer) = match (index(self.level_of(thing)), index(self.leads_to(thing))) {
                (Some(at), _) if thing.look.is(ACTOR) => {
                    let (level, name) = (name_of(graph, levels[at]), show(thing.look.name()));
                    game.say(&format!("! [spawn_overlays] level_cut {level}: the actor template {name} is on this level, kept"));
                    continue;
                }
                (Some(at), _) => (at, false),
                (None, Some(at)) => (at, true),
                (None, None) => continue,
            };
            counts[at][changer as usize] += 1;
            doomed.push((id, at));
        }

        for &(id, at) in &doomed {
            let thing = self.list.get(id);
            let story_object = game.own_line(thing, b"story_object", b"story_id");
            let look = &thing.look;
            if look.story != NO_STORY || look.spawn_story != NO_STORY || story_object.is_some() {
                game.say(&format!(
                    "! [spawn_overlays] level_cut {}: removed {} ({}) with story_id {}, spawn_story_id {}, story_object '{}' - scripts using it will fail",
                    name_of(graph, levels[at]), show(look.name()), show(look.section_name()), look.story as i32, look.spawn_story as i32,
                    show(&story_object.unwrap_or_default())
                ));
            }
            self.remove(id);
        }
        for (level, [on, changers]) in levels.iter().zip(counts) {
            let name = name_of(graph, *level);
            game.say(&format!("* [spawn_overlays] level_cut {name}: -{on} templates on it, -{changers} level changers into it"));
        }
        doomed.len() as u32
    }

    /// Removes the game's own objects on levels that a pack has built anew, and the level changers to them: the pack
    /// brings its own. The actor stays, and is put where its place is in the new graph.
    fn retire(&mut self, rebuilt: &[u32]) -> Vec<Retired> {
        let (game, graph) = (self.game, self.graph);
        let anew = |level: &u32| rebuilt.contains(level);
        let mut retired = Vec::new();
        let ids: Vec<Id> = self.list.all.keys().copied().collect();
        for id in ids {
            let thing = *self.list.get(id);
            let look = &thing.look;
            let on = self.level_of(&thing).filter(anew);
            if let Some(level) = on.filter(|_| look.is(ACTOR)) {
                let (level_name, name) = (name_of(graph, level), show(look.name()));
                let result = self.change(id, |_, actor| relocate(actor, graph, level, actor.look.position));
                game.say(&match result {
                    Err(why) => format!("! [spawn_overlays] rebuilt level '{level_name}': the actor template {name} cannot be placed: {why}"),
                    Ok(()) => format!(
                        "! [spawn_overlays] rebuilt level '{level_name}': the actor template {name} is on it, kept and placed by its position"
                    ),
                });
                continue;
            }
            let Some(level) = on.or_else(|| self.leads_to(&thing).filter(anew)) else { continue };
            let entry = Retired {
                name: look.name().into(),
                section: look.section_name().into(),
                story_object: self.story_object(&thing),
                story: look.story,
                spawn_story: look.spawn_story,
                level,
                changer: look.is(CHANGER),
            };
            retired.push((id, entry));
        }
        for (id, _) in &retired {
            self.remove(*id);
        }
        retired.into_iter().map(|(_, entry)| entry).collect()
    }

    /// Levels that were built anew without objects of the pack: those of the game are put where their places are in the
    /// new graph, and so is where level changers to these levels lead to.
    fn put_anew(&mut self, levels: &[u32]) {
        let (game, graph) = (self.game, self.graph);
        let index = |level: Option<u32>| levels.iter().position(|l| Some(*l) == level);
        let mut counts = vec![[0_u32; 2]; levels.len()]; // of objects and level changers
        let ids: Vec<Id> = self.list.all.keys().copied().collect();
        for id in ids {
            let thing = *self.list.get(id);
            let name = show(thing.look.name());
            if let Some(at) = index(self.level_of(&thing)) {
                match self.change(id, |_, t| relocate(t, graph, levels[at], t.look.position)) {
                    Ok(()) => counts[at][0] += 1,
                    Err(why) => {
                        let level = name_of(graph, levels[at]);
                        game.say(&format!("! [spawn_overlays] rebuilt level '{level}': {name} cannot be placed: {why}"));
                    }
                }
            }
            if let Some(at) = index(self.leads_to(&thing)) {
                match self.change(id, |_, t| resolve_destination(t, graph)) {
                    Ok(()) => counts[at][1] += 1,
                    Err(Refused::NoLevel(why)) => self.cannot_lead(levels[at], &name, &show(&why)),
                    Err(Refused::Because(why)) => self.cannot_lead(levels[at], &name, &why),
                }
            }
        }
        for (level, [on, changers]) in levels.iter().zip(counts) {
            game.say(&format!(
                "* [spawn_overlays] rebuilt level '{}': {on} base templates on it kept and placed by their position, {changers} level changers into it re-resolved",
                name_of(graph, *level)
            ));
        }
    }

    fn cannot_lead(&self, level: u32, name: &str, why: &str) {
        let level = name_of(self.graph, level);
        self.game.say(&format!("! [spawn_overlays] rebuilt level '{level}': level changer {name} cannot lead into it: {why}"));
    }

    /// After the packs: level changers that went and that no pack brings back, and objects that scripts know by a story
    /// id that nothing has now. Those that `[spawn_remove]` names are not told.
    fn report_retired(&self, rebuilt: &[u32], retired: &[Retired]) {
        let wanted_away = self.game.lines(REMOVE);
        for &level in rebuilt {
            let level_name = name_of(self.graph, level);
            let (mut count, mut missing) = (0, 0);
            for gone in retired.iter().filter(|r| r.level == level) {
                count += 1;
                if wanted_away.iter().any(|l| l.first.text().eq_ignore_ascii_case(&gone.name)) {
                    continue;
                }
                let copied = !self.list.named(&gone.name).is_empty();
                missing += !copied as u32;
                let lost = |spawn, id| id != NO_STORY && !self.list.story_taken(spawn, id);
                if gone.changer {
                    if !copied {
                        let name = show(&gone.name);
                        self.game.say(&format!("! [spawn_overlays] rebuilt level '{level_name}': level changer {name} is not in the pack, removed"));
                    }
                } else if lost(false, gone.story) || lost(true, gone.spawn_story) || (!gone.story_object.is_empty() && !copied) {
                    self.game.say(&format!(
                        "! [spawn_overlays] rebuilt level '{level_name}': {} ({}) with story_id {}, spawn_story_id {}, story_object '{}' is not in the pack, removed - scripts using it will fail",
                        show(&gone.name), show(&gone.section), gone.story as i32, gone.spawn_story as i32, show(&gone.story_object)
                    ));
                }
            }
            self.game.say(&format!(
                "* [spawn_overlays] rebuilt level '{level_name}': -{count} base templates on it and level changers into it, taken from the pack; {missing} not in the pack"
            ));
        }
    }

    /// Whoever steps into two level changers to different levels cannot know where that leads.
    fn report_overlapping_changers(&self) {
        let all: Vec<_> = self
            .list
            .all
            .iter()
            .filter(|(_, t)| t.thing.look.is(CHANGER))
            .filter_map(|(&id, t)| {
                let level = self.graph.level_of(t.thing.look.vertex)?;
                let shapes = self.game.shapes(&t.thing);
                let radius = shapes.into_iter().fold(0.0, |so_far, shape| reach(so_far, shape.unwrap_or_else(box_reach)));
                Some((id, &t.thing.look, level, radius))
            })
            .collect();
        for (i, (a_id, a, level, a_reach)) in all.iter().enumerate() {
            for (b_id, b, _, b_reach) in all[i + 1..].iter().filter(|b| b.2 == *level) {
                // The same text has the same address.
                if a.dest_level != b.dest_level && a.position.distance_to(b.position) < a_reach + b_reach {
                    let changer = |look: &super::host::Look, id: &Id| {
                        format!("{} (-> {}, {})", show(look.name()), show(look.leads_to()), self.list.source(*id))
                    };
                    self.game.say(&format!(
                        "! [spawn_overlays] {}: level changers {} and {} overlap",
                        name_of(self.graph, *level),
                        changer(a, a_id),
                        changer(b, b_id)
                    ));
                }
            }
        }
    }
}
