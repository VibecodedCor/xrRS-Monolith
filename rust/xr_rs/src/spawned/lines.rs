//! What the lines of `[spawn_patch@name]` and `[spawn_add@name]` in `spawn_overlays.ltx` make of an object.

use super::host::{level_id, name_of, show, value, Game, Thing, Which, ALIFE, CHANGER, RESTRICTOR, SHAPED, SMART_COVER, TERRAIN};
use super::rules::{
    floats, integer, is_on, is_switch, key_kind, loophole, restrictor_type, trim, unescape, vector, ADD_APART, COVER, OVERLAY_FILE, PATCH_APART,
    POSITION_LIMIT,
};
use super::templates::Templates;
use crate::configs::{Item, Sect};
use crate::math::Vec3;
use crate::navigation::whole_map::Map;

const DEFAULT_CHANGER_HINT: &[u8] = b"level_changer_invitation";
/// Names of levels are copied to buffers of this size.
const NAME_LIMIT: usize = 256;
/// Longer ones do not fit behind `[logic] cfg =`.
const CFG_LIMIT: usize = 505;

fn cut(text: &[u8]) -> Vec<u8> {
    if text.len() > 64 {
        [&text[..64], b"..."].concat()
    } else {
        text.into()
    }
}

fn place(v: Vec3) -> String {
    super::host::place(v)
}

/// A section, and what it is applied to
pub(super) struct Edit<'a> {
    pub(super) section: &'a Sect,
    pub(super) game: &'a Game<'a>,
    pub(super) graph: &'a Map,
}

/// Null reads as none, which is a line without a value.
pub(super) fn value_of(line: &Item) -> Option<&[u8]> {
    (!line.second.c_text().is_null()).then(|| line.second.text())
}

/// The file that a line is from
pub(super) fn source_of(line: Option<&Item>) -> &[u8] {
    line.filter(|l| !l.filename.c_text().is_null()).map_or(OVERLAY_FILE, |l| l.filename.text())
}

impl<'a> Edit<'a> {
    fn line(&self, key: &[u8]) -> Option<&'a Item> {
        self.section.line(key)
    }

    fn exists(&self, key: &[u8]) -> bool {
        self.line(key).is_some()
    }

    /// The value of a line, if there is one that is not empty
    fn value(&self, key: &[u8]) -> Option<&'a [u8]> {
        value_of(self.line(key)?).filter(|v| !v.is_empty())
    }

    pub(super) fn source(&self, key: &[u8]) -> &'a [u8] {
        source_of(self.line(key))
    }

    /// The file of the first line stands for all.
    pub(super) fn section_source(&self) -> &'a [u8] {
        source_of(self.section.lines().first())
    }

    fn log(&self, parts: &[&[u8]]) {
        self.game.say_bytes(&parts.concat());
    }

    pub(super) fn skip_from(&self, source: &[u8], key: &[u8], reason: &[u8]) {
        self.log(&[b"! [spawn_overlays] ", source, b" [", self.section.name.text(), b"] ", key, b": ", reason]);
    }

    pub(super) fn skip(&self, key: &[u8], reason: &str) {
        self.skip_from(self.source(key), key, reason.as_bytes());
    }

    pub(super) fn no_level(&self, key: &[u8], level: &[u8]) {
        let section = self.section.name.text();
        self.log(&[b"- [spawn_overlays] ", self.source(key), b" [", section, b"] ", key, b": level '", level, b"' is not installed, skipped"]);
    }

    fn level(&self, name: &[u8]) -> Option<u32> {
        level_id(self.graph, name)
    }

    /// The value of a line that `[spawn_add@]` cannot do without
    fn required(&self, key: &[u8]) -> Option<&'a [u8]> {
        let value = self.value(key);
        if value.is_none() {
            let source = if self.exists(key) { self.source(key) } else { self.section_source() };
            self.skip_from(source, key, b"missing, section skipped");
        }
        value
    }

    fn required_vector(&self, key: &[u8]) -> Option<Vec3> {
        let v = vector(self.required(key)?);
        if v.is_none() {
            self.skip(key, "must be x, y, z, each within 100000; section skipped");
        }
        v
    }

    /// An angle, if the value is right
    fn angle(&self, key: &[u8], value: &[u8]) -> Option<Vec3> {
        let v = vector(value);
        if v.is_none() {
            self.skip(key, "must be x, y, z in radians, each within 100000; ignored");
        }
        v
    }

    fn switch(&self, key: &[u8]) -> Option<bool> {
        let value = self.value(key)?;
        if !is_switch(value) {
            self.skip(key, "must be true, false, yes, no, on, off, 1 or 0; ignored");
            return None;
        }
        Some(is_on(value))
    }

    /// The new story id, if it is right and still free. `templates`: none for an object that is not in the list yet
    fn story(&self, key: &[u8], value: &[u8], old: u32, spawn: bool, templates: Option<&mut Templates>) -> Option<u32> {
        let Some(id) = integer(value, false, -1, u32::MAX as i64) else {
            self.skip(key, "must be an integer from -1 to 4294967295; ignored");
            return None;
        };
        let id = id as u32; // -1: none
        if templates.is_some_and(|t| !t.change_story(spawn, old, id)) {
            self.skip(key, if spawn { "spawn_story_id is already taken" } else { "story_id is already taken" });
            return None;
        }
        Some(id)
    }

    /// The keys that both sections share. Whether it was applied, `None` if it is another key
    fn object_key(&self, object: &mut Thing, key: &[u8], value: &[u8], templates: Option<&mut Templates>) -> Option<bool> {
        let alife = object.look.is(ALIFE);
        Some(match key {
            b"direction" => {
                let angle = self.angle(key, value);
                object.look.angle = angle.unwrap_or(object.look.angle);
                angle.is_some()
            }
            b"custom_data" => {
                let (mut data, mut rest) = (Vec::with_capacity(value.len()), value);
                while !rest.is_empty() {
                    let (c, len) = unescape(rest);
                    data.push(c);
                    rest = &rest[len..];
                }
                self.game.set_text(object, Which::CustomData, &data);
                true
            }
            b"custom_data_cfg" if object.look.is(TERRAIN) => {
                // It would become [logic], which a smart terrain never reads.
                self.skip(key, "smart terrains read [smart_terrain] cfg, not [logic], use custom_data; ignored");
                false
            }
            b"custom_data_cfg" if value.len() > CFG_LIMIT => {
                self.skip(key, "has more than 505 characters; ignored");
                false
            }
            b"custom_data_cfg" => {
                self.game.set_text(object, Which::CustomData, &[b"[logic]\ncfg = ", value].concat());
                true
            }
            b"story_id" if alife => {
                let id = self.story(key, value, object.look.story, false, templates);
                object.look.story = id.unwrap_or(object.look.story);
                id.is_some()
            }
            b"spawn_story_id" if alife => {
                let id = self.story(key, value, object.look.spawn_story, true, templates);
                object.look.spawn_story = id.unwrap_or(object.look.spawn_story);
                id.is_some()
            }
            b"object_flags" if alife => {
                let flags = integer(value, true, 0, u32::MAX as i64);
                match flags {
                    Some(flags) => object.look.flags = flags as u32,
                    None => self.skip(key, "must be an unsigned integer up to 0xFFFFFFFF; ignored"),
                }
                flags.is_some()
            }
            _ => return None,
        })
    }

    /// A box or a sphere instead of all shapes of an object that has some. New objects need one of them, and `Err`
    /// skips their section; patches ignore what is wrong.
    fn shape(&self, object: &mut Thing, required: bool) -> Result<bool, ()> {
        let outcome = if required { "section skipped" } else { "ignored" };
        let (cube, sphere) = (self.value(b"box"), self.value(b"sphere"));
        if !object.look.is(SHAPED) {
            for (key, value) in [(&b"box"[..], cube), (b"sphere", sphere)] {
                if value.is_some() {
                    self.skip(key, "not a shaped object, ignored");
                }
            }
            return Ok(false);
        }
        let mut size = [0.0; 3];
        let volume = |good: bool, size: &[f32]| good && !size.iter().any(|&v| v <= 0.0);
        let shape = match (cube, sphere) {
            (None, None) if !required => return Ok(false),
            (Some(_), Some(_)) | (None, None) => {
                let what = if cube.is_some() { "box and sphere are both given" } else { "a shaped object needs box or sphere" };
                self.skip_from(self.section_source(), b"box", format!("{what}, {outcome}").as_bytes());
                return Err(());
            }
            (Some(value), None) => {
                if !volume(floats(value, POSITION_LIMIT, &mut size), &size) {
                    self.skip(b"box", &format!("must be width, height, depth, all above 0 and at most 100000; {outcome}"));
                    return Err(());
                }
                1
            }
            (None, Some(value)) => {
                if !volume(floats(value, POSITION_LIMIT, &mut size[..1]), &size[..1]) {
                    self.skip(b"sphere", &format!("must be a radius above 0 and at most 100000; {outcome}"));
                    return Err(());
                }
                2
            }
        };
        (object.look.shape, object.look.size) = (shape, size);
        Ok(true)
    }

    fn restrictor(&self, object: &mut Thing) -> bool {
        let key = b"restrictor_type";
        let Some(value) = self.value(key) else { return false };
        if !object.look.is(RESTRICTOR) {
            self.skip(key, "not a space restrictor, ignored");
            return false;
        }
        match restrictor_type(value) {
            Some(kind) => object.look.restrictor = kind,
            None => {
                self.skip(key, "must be default_none, default_out, default_in, none, in or out; ignored");
                return false;
            }
        }
        true
    }

    /// Where a level changer that there is already leads to. How many keys were applied. A `dest_level` that is empty,
    /// not installed or without a place skips all three.
    fn destination(&self, object: &mut Thing, name: &[u8]) -> u32 {
        const LEVEL: &[u8] = b"dest_level";
        const POSITION: &[u8] = b"dest_position";
        const DIRECTION: &[u8] = b"dest_direction";
        let (level, position, direction) = (self.value(LEVEL), self.value(POSITION), self.value(DIRECTION));
        if self.exists(LEVEL) && level.is_none() {
            self.skip(
                LEVEL,
                match (position, direction) {
                    (Some(_), Some(_)) => "missing value, dest_position and dest_direction skipped",
                    (Some(_), None) => "missing value, dest_position skipped",
                    (None, Some(_)) => "missing value, dest_direction skipped",
                    (None, None) => "missing value",
                },
            );
            return 0;
        }
        let given = [(LEVEL, level), (POSITION, position), (DIRECTION, direction)];
        let Some((first, _)) = given.iter().find(|(_, value)| value.is_some()) else { return 0 };
        if !object.look.is(CHANGER) {
            self.skip(first, "not a level changer");
            return 0;
        }

        if let Some(level) = level {
            if self.level(level).is_none() {
                self.no_level(LEVEL, level);
                return 0;
            }
            if position.is_none() {
                self.skip(LEVEL, "needs a dest_position key, coordinates do not carry over between levels");
                return 0;
            }
        }

        // The direction only counts with a place that is right, or without any.
        let angle = direction.and_then(|value| self.angle(DIRECTION, value));
        let turn = |object: &mut Thing| {
            object.look.dest_angle = angle.unwrap_or(object.look.dest_angle);
            angle.is_some() as u32
        };
        let Some(position) = position else { return turn(object) };
        let Some(position) = vector(position) else {
            self.skip(POSITION, "must be x, y, z, each within 100000; ignored");
            self.lost_direction(angle);
            return 0;
        };
        // Without a level it stays the one it is, which need not be installed.
        let to = level.unwrap_or(object.look.leads_to()).to_vec();
        let Some(id) = self.level(&to) else {
            self.no_level(POSITION, &to);
            return 0;
        };
        let Some((vertex, node, _)) = self.graph.nearest(id, position) else {
            self.skip_from(self.source(POSITION), POSITION, &[b"destination level '", &to[..], b"' has no graph vertices"].concat());
            self.lost_direction(angle);
            return 0;
        };
        (object.look.dest_position, object.look.dest_vertex, object.look.dest_node) = (position, vertex, node);
        self.game.set_text(object, Which::DestLevel, &to);
        self.log(&[b"* [spawn_overlays] spawn_patch: ", name, b" leads to ", &to, format!("({vertex}) {}", place(position)).as_bytes()]);
        1 + turn(object)
    }

    fn lost_direction(&self, angle: Option<Vec3>) {
        if angle.is_some() {
            self.skip(b"dest_direction", "skipped with the refused dest_position");
        }
    }

    /// Where a new level changer leads to and what it asks. False if the section is to be skipped
    fn changer(&self, object: &mut Thing) -> bool {
        if !object.look.is(CHANGER) {
            for key in [&b"dest_level"[..], b"dest_position", b"dest_direction", b"silent_mode", b"hint"] {
                if self.value(key).is_some() {
                    self.skip(key, "not a level changer, ignored");
                }
            }
            return true;
        }
        let Some(level) = self.required(b"dest_level") else { return false };
        let Some(position) = self.required_vector(b"dest_position") else { return false };
        if level.len() >= NAME_LIMIT {
            self.skip(b"dest_level", "has 256 characters or more, section skipped");
            return false;
        }
        object.look.dest_position = position;
        self.game.set_text(object, Which::DestLevel, level);
        if let Some(angle) = self.value(b"dest_direction").and_then(|value| self.angle(b"dest_direction", value)) {
            object.look.dest_angle = angle;
        }
        if let Some(silent) = self.switch(b"silent_mode") {
            object.look.silent = silent as i32;
        }
        self.game.set_text(object, Which::Hint, self.value(b"hint").unwrap_or(DEFAULT_CHANGER_HINT));
        true
    }

    /// The keys of a smart cover. How many were applied, or the key that is wrong and why
    fn cover(&self, object: &mut Thing) -> Result<u32, (&'static [u8], Vec<u8>)> {
        let (new_description, open) = (self.value(b"description"), self.value(b"loopholes"));
        let description = new_description.unwrap_or(object.look.description()).to_vec();
        let mut ids = Vec::new();
        if new_description.is_some() || open.is_some() {
            let key = if new_description.is_some() { &b"description"[..] } else { b"loopholes" };
            let Some(known) = self.game.loopholes(&description) else {
                return Err((key, [b"'", &cut(&description)[..], b"' is not in smart_covers.descriptions"].concat()));
            };
            ids = known;
        }

        let mut enabled = vec![open.is_none() as u8; ids.len()];
        if let Some(list) = open {
            for (i, item) in list.split(|&c| c == b',').enumerate() {
                match loophole(list, i, ids.iter().map(|id| &id[..])) {
                    -2 => {} // empty
                    -1 => {
                        let item = cut(trim(item));
                        let reason = [b"'", &item[..], b"' is not a loophole of '", &cut(&description), b"', dropped"].concat();
                        self.skip_from(self.source(b"loopholes"), b"loopholes", &reason);
                    }
                    found => enabled[found as usize] = 1,
                }
            }
            if !enabled.contains(&1) {
                return Err((b"loopholes", [b"no loophole of '", &cut(&description)[..], b"' kept"].concat()));
            }
        }

        let mut applied = 0;
        let numbers = [
            (&b"hold_position_time"[..], &mut object.look.hold_time),
            (b"enter_min_enemy_distance", &mut object.look.enter_distance),
            (b"exit_min_enemy_distance", &mut object.look.exit_distance),
        ];
        for (key, to) in numbers {
            let Some(value) = self.value(key) else { continue };
            let mut v = [0.0];
            if floats(value, POSITION_LIMIT, &mut v) && v[0] >= 0.0 {
                *to = v[0];
                applied += 1;
            } else {
                self.skip(key, "must be a number from 0 to 100000; ignored");
            }
        }
        let fire = self.switch(b"can_fire");
        if let Some(fire) = fire {
            object.look.fire = fire as i32;
            applied += 1;
        }
        if let Some(combat) = self.switch(b"is_combat_cover") {
            object.look.combat = combat as i32;
            applied += 1;
            if fire.is_none() {
                // as when the cover is made
                object.look.fire = (combat || self.section_fires(object)) as i32;
            }
        }
        if new_description.is_none() && open.is_none() {
            return Ok(applied);
        }
        self.game.set_cover(object, &description, &ids, &enabled);
        Ok(applied + new_description.is_some() as u32 + open.is_some() as u32)
    }

    /// `can_fire` of the object's section
    fn section_fires(&self, object: &Thing) -> bool {
        value(self.game.system, object.look.section_name(), b"can_fire").flatten().is_some_and(is_on)
    }

    /// `[spawn_patch@name]`. Whether anything has changed
    pub(super) fn patch(&self, object: &mut Thing, name: &[u8], templates: &mut Templates) -> bool {
        let summary = self.section_source();
        let alife = object.look.is(ALIFE);
        let on = if alife { self.graph.level_of(object.look.vertex) } else { Some(0) };
        let Some(mut level) = on else {
            self.skip_from(summary, name, b"template has an invalid graph vertex");
            return false;
        };
        if self.exists(b"level") {
            let Some(level_name) = self.value(b"level") else {
                self.skip(b"level", "missing value");
                return false;
            };
            let Some(id) = self.level(level_name) else {
                self.no_level(b"level", level_name);
                return false;
            };
            if !self.exists(b"position") {
                self.skip(b"level", "needs a position key, coordinates do not carry over between levels");
                return false;
            }
            if self.required_vector(b"position").is_none() {
                return false;
            }
            level = id;
        }

        let (mut applied, mut position) = (0, None);
        for line in self.section.lines() {
            let key = line.first.text();
            let Some(value) = value_of(line) else {
                // An empty dest_level is told with the keys that it skips.
                if key != b"dest_level" {
                    self.skip(key, "missing value");
                }
                continue;
            };
            let kind = key_kind(key);
            if kind & PATCH_APART != 0 || (kind & COVER != 0 && object.look.is(SMART_COVER)) {
                continue;
            }
            if key == b"position" {
                position = vector(value);
                if position.is_none() {
                    self.skip(key, "must be x, y, z, each within 100000; ignored");
                }
                continue;
            }
            match self.object_key(object, key, value, Some(templates)) {
                Some(done) => applied += done as u32,
                None => self.skip(key, "unknown key"),
            }
        }

        if let Some(position) = position {
            if !alife {
                self.skip(b"position", "template is not an alife object");
            } else if let Some((vertex, node, distance)) = self.graph.nearest(level, position) {
                (object.look.position, object.look.vertex, object.look.node, object.look.distance) = (position, vertex, node, distance);
                applied += 1;
                self.game.say(&format!(
                    "* [spawn_overlays] spawn_patch: {} moved to {}({vertex}) {}",
                    show(name),
                    name_of(self.graph, level),
                    place(position)
                ));
            } else {
                self.skip(b"position", &format!("level {level} has no graph vertices"));
            }
        }

        applied += self.destination(object, name);
        applied += (self.shape(object, false) == Ok(true)) as u32;
        applied += self.restrictor(object) as u32;
        if object.look.is(SMART_COVER) {
            match self.cover(object) {
                Ok(keys) => applied += keys,
                Err((key, reason)) => self.skip_from(self.source(key), key, &[&reason[..], b", smart cover keys skipped"].concat()),
            }
        }
        if applied != 0 {
            let (name, section, summary) = (show(name), show(object.look.section_name()), show(summary));
            self.game.say(&format!("* [spawn_overlays] spawn_patch: {name} ({section}) {applied} keys applied ({summary})"));
        }
        applied != 0
    }

    /// What a new object of `[spawn_add@name]` is and where: its section, the name and number of its level, and the place.
    /// `None` if a line is missing or wrong
    pub(super) fn what_and_where(&self) -> Option<(&'a [u8], &'a [u8], u32, Vec3)> {
        let (what, on, at) = (self.required(b"section"), self.required(b"level"), self.required_vector(b"position"));
        let (what, on, at) = (what?, on?, at?);
        let Some(id) = self.level(on) else {
            self.no_level(b"level", on);
            return None;
        };
        Some((what, on, id, at))
    }

    /// All but the place of a new object of `[spawn_add@name]`. False if the section is to be skipped
    pub(super) fn add(&self, object: &mut Thing) -> bool {
        if self.shape(object, true).is_err() || !self.changer(object) {
            return false;
        }
        self.restrictor(object);
        for line in self.section.lines() {
            let key = line.first.text();
            let Some(value) = value_of(line).filter(|v| !v.is_empty()) else {
                self.skip(key, "missing value");
                continue;
            };
            let kind = key_kind(key);
            if kind & ADD_APART != 0 || (kind & COVER != 0 && object.look.is(SMART_COVER)) {
                continue;
            }
            if self.object_key(object, key, value, None).is_none() {
                self.skip(key, "unknown key");
            }
        }
        if !object.look.is(SMART_COVER) {
            return true;
        }
        if self.required(b"description").is_none() {
            return false;
        }
        if let Err((key, reason)) = self.cover(object) {
            self.skip_from(self.source(key), key, &[&reason[..], b", section skipped"].concat());
            return false;
        }
        true
    }
}
