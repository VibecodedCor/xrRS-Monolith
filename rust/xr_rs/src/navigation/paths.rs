//! All patrol paths of the game: those of `all.spawn`, of `patrol_paths.ltx`, of the spawn files of mods and of packs. On which
//! cell each point stands and to which place of the map of all levels it belongs. Was in `src/xrGame/patrol_path*` and
//! `patrol_point*`. How they are walked along is in [`super::patrol`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::game_graph::CrossCell;
use super::level_graph::LevelGraph;
use super::patrol::{Link, Path, Point};
use super::patrol_ffi::CPath;
use super::whole_map::{Level, Map};
use crate::configs::{Config, Sect};
use crate::core_code::stream::{Error, Reader, Writer};
use crate::core_code::text;
use crate::math::Vec3;
use crate::num;
use crate::spawned::host::{bytes, cut, show};
use std::ffi::{CStr, c_char};
use core::ptr::null;
use std::collections::BTreeMap;
use std::ffi::CString;

/// Not on the map for characters
pub const NOWHERE: u32 = u32::MAX;
const NO_CROSSING: u16 = u16::MAX;
/// Cells are looked for from a bit above the point.
const ABOVE: f32 = 0.15;

/// In files of the SDK (`LevelGameDef.h`)
const PATHS: u32 = 0x1000;
const VERSION: u16 = 0x13;
const CHUNK_VERSION: u32 = 1;
const CHUNK_POINTS: u32 = 2;
const CHUNK_LINKS: u32 = 3;
const CHUNK_NAME: u32 = 5;

/// What only few want to know of a point. `SPatrolPointMore` in `src/xrGame/patrol_path.h`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct More {
    pub name: *const c_char,
    pub flags: u32,
    /// Its place on the map of all levels
    pub crossing: u16,
    /// The cell is that of the nearest place, because its level was not there yet.
    pub is_rough: bool,
}

/// A point that is not in a path yet
#[derive(Clone, Debug)]
struct Draft {
    id: u32,
    name: CString,
    place: Vec3,
    flags: u32,
    cell: u32,
    crossing: u16,
    is_rough: bool,
    links: Vec<Link>,
}

/// `CPatrolPath`. It stays where it is, because C++ looks into it.
#[repr(C)]
pub struct Way {
    face: CPath,
    more_face: *const More,
    points: Vec<Point>,
    links: Vec<Link>,
    more: Vec<More>,
    _names: Vec<CString>,
}

// SAFETY: the pointers lead into what it has itself.
unsafe impl Send for Way {}

fn c_text(text: &[u8]) -> CString {
    CString::new(text).unwrap_or_default()
}

impl Draft {
    fn new(id: u32, name: &[u8], place: Vec3, flags: u32) -> Self {
        Draft { id, name: c_text(name), place, flags, cell: NOWHERE, crossing: NO_CROSSING, is_rough: false, links: Vec::new() }
    }

    /// To the nearest place of a level. False if there is none
    fn approach(&mut self, map: &Map, level: u32) -> bool {
        let Some((vertex, cell, _)) = map.nearest(level, self.place) else { return false };
        (self.crossing, self.cell, self.is_rough) = (vertex as u16, cell, true);
        true
    }
}

/// The points in the order of their numbers. Of two with one number the first counts.
fn finish(mut drafts: Vec<Draft>) -> Box<Way> {
    drafts.sort_by_key(|d| d.id);
    drafts.dedup_by_key(|d| d.id);
    let mut way = Box::new(Way {
        face: CPath::EMPTY,
        more_face: null(),
        points: Vec::with_capacity(drafts.len()),
        links: Vec::new(),
        more: Vec::with_capacity(drafts.len()),
        _names: Vec::with_capacity(drafts.len()),
    });
    for d in &drafts {
        let first_link = way.links.len() as u32;
        way.links.extend_from_slice(&d.links);
        way.points.push(Point { position: d.place, id: d.id, first_link, link_count: d.links.len() as u32, cell: d.cell });
        way.more.push(More { name: d.name.as_ptr(), flags: d.flags, crossing: d.crossing, is_rough: d.is_rough });
    }
    way._names = drafts.into_iter().map(|d| d.name).collect();
    way.face = CPath::of(&way.points, &way.links);
    way.more_face = way.more.as_ptr();
    way
}

/// The level that is played
pub struct Here<'a> {
    pub level: &'a LevelGraph<'a>,
    pub id: u32,
    pub table: &'a [CrossCell],
    pub map: &'a Map,
}

impl Here<'_> {
    /// Puts a point that is not on its cell in the middle of it.
    fn correct(&self, point: &mut Point, more: &mut More) {
        if !self.level.valid_position(point.position) || !self.level.valid(point.cell) {
            return;
        }
        if !self.level.inside(point.cell, point.position) {
            point.position = self.level.position(point.cell);
        }
        more.crossing = self.table.get(point.cell as usize).map_or(NO_CROSSING, |c| c.vertex_id);
    }

    /// Finds the cell of a rough point, now that its level is there.
    fn resolve(&self, point: &mut Point, more: &mut More, name: &CString) -> bool {
        if !more.is_rough || self.map.level_of(more.crossing.into()) != Some(self.id) {
            return false;
        }
        more.is_rough = false;
        let p = point.position;
        let say = |what: &str| {
            log(&format!(
                "! [spawn_overlays] patrol point {} at [{:.1},{:.1},{:.1}] {what}, nearest game vertex kept", show(name.to_bytes()), p.x, p.y, p.z
            ));
        };
        if !self.level.valid_position(p) {
            say("is outside the AI map");
            return false;
        }
        let cell = self.level.vertex_id(Vec3::new(p.x, p.y + ABOVE, p.z));
        if !self.level.valid(cell) {
            say("has no AI node");
            return false;
        }
        point.cell = cell;
        self.correct(point, more);
        true
    }

    /// `resolve_offmesh`: a point beside the cells, such as one to look or fly to, has a place of the game graph but no cell. It gets
    /// the nearest cell of that place. `cells`: those of each place, found when the first point asks
    fn resolve_beside(&self, point: &mut Point, more: &More, cells: &mut Option<Cells>) -> bool {
        let place = u32::from(more.crossing);
        if point.cell != NOWHERE || self.map.level_of(place) != Some(self.id) {
            return false;
        }
        let nearest = cells
            .get_or_insert_with(|| Cells::of(self.table, self.level.vertex_count()))
            .at(more.crossing)
            .map(|cell| (self.level.distance(cell, point.position), cell))
            .reduce(|best, next| if next.0 < best.0 { next } else { best });
        let Some((_, cell)) = nearest else { return false };
        point.cell = cell;
        true
    }
}

/// The cells of a level by the place that they belong to
struct Cells(Vec<(u16, u32)>);

impl Cells {
    /// None if the level and its table were not built together: the numbers of the cells mean something else then.
    fn of(table: &[CrossCell], count: u32) -> Self {
        let mut all = vec![];
        if table.len() == count as usize {
            all.extend(table.iter().zip(0..).map(|(cell, number)| ({ cell.vertex_id }, number)));
            all.sort_unstable();
        }
        Cells(all)
    }

    fn at(&self, place: u16) -> impl Iterator<Item = u32> + '_ {
        let from = self.0.partition_point(|&(of, _)| of < place);
        self.0[from..].iter().take_while(move |(of, _)| *of == place).map(|&(_, cell)| cell)
    }
}

#[cfg(test)]
mod cell_tests {
    use super::*;

    #[test]
    fn a_place_has_its_cells_in_order() {
        let table: Vec<CrossCell> = [3, 1, 3, 2].map(|vertex_id| CrossCell { vertex_id, distance: 0.0 }).into();
        let cells = Cells::of(&table, 4);
        assert_eq!([0, 1, 2, 3].map(|place| cells.at(place).collect::<Vec<_>>()), [vec![], vec![1], vec![3], vec![0, 2]]);
        assert_eq!(Cells::of(&table, 5).at(3).count(), 0);
    }
}

fn log(text: &str) {
    crate::configs::log(&bytes(text));
}

impl Way {
    pub fn path(&self) -> Path<'_> {
        Path { points: &self.points, links: &self.links }
    }
    pub fn points(&self) -> &[Point] {
        &self.points
    }
    /// Of each point
    pub fn more(&self) -> &[More] {
        &self.more
    }
    /// The point of this number, by its place in the lists
    pub fn index(&self, id: u32) -> Option<usize> {
        self.points.binary_search_by_key(&id, |p| p.id).ok()
    }

    /// The name of a point
    pub(super) fn name_of(&self, id: u32) -> &CStr {
        // SAFETY: it has the names itself.
        self.index(id).map_or(c"", |i| unsafe { CStr::from_ptr(self.more[i].name) })
    }

    /// The first point on the map for characters: where it is on the map of all levels
    pub fn first_crossing(&self) -> Option<u32> {
        self.points.iter().zip(&self.more).find(|(p, _)| p.cell != NOWHERE).map(|(_, m)| m.crossing.into())
    }

    /// Goes by the first point that has a cell.
    pub fn is_on_level(&self, map: &Map, level: u32) -> bool {
        self.first_crossing().and_then(|v| map.level_of(v)) == Some(level)
    }

    /// Puts a point at another place of the map of all levels. A rough one waits there until its level is loaded.
    pub fn relocate(&mut self, index: usize, map: &Map, vertex: u32, is_rough: bool) {
        let more = &mut self.more[index];
        (more.crossing, more.is_rough) = (vertex as u16, is_rough);
        if is_rough {
            self.points[index].cell = map.graph().vertex(vertex).level_vertex_id();
        }
    }

    /// The level was built anew, so its points only keep the nearest place. How many
    fn loosen(&mut self, map: &Map, level: u32) -> u32 {
        let mut count = 0;
        for i in 0..self.points.len() {
            if self.points[i].cell == NOWHERE || map.level_of(self.more[i].crossing.into()) != Some(level) {
                continue;
            }
            if let Some((vertex, ..)) = map.nearest(level, self.points[i].position) {
                self.relocate(i, map, vertex, true);
                count += 1;
            }
        }
        count
    }

    /// Gives a cell to each point that has none, up to the first that is on another level. `is_here`: does not look at the
    /// level.
    fn mend(&mut self, name: &[u8], is_here: bool, here: &Here) {
        for (point, more) in self.points.iter_mut().zip(&self.more) {
            if !is_here && here.map.level_of(more.crossing.into()) != Some(here.id) {
                return;
            }
            if !here.level.valid(point.cell) {
                let before = point.cell;
                point.cell = here.level.nearest_of_all(point.position);
                // SAFETY: the way has its names.
                let of = unsafe { std::ffi::CStr::from_ptr(more.name) }.to_bytes();
                log(&format!(
                    "! [CPatrolPathStorage::safe_path]: path [{}] pp [{}] level_vertex_id [{before}] -> {}", show(name), show(of), point.cell
                ));
            }
        }
    }

    // ---- files ----

    /// As it lies in `all.spawn`
    fn read(r: &mut Reader) -> Result<Box<Self>, Error> {
        let mut drafts: Vec<Draft> = Vec::new();
        let points = r.open_chunk(1)?; // none if it has no points
        let (mut all, mut end) = (points.as_ref().map(|all| all.reader()), None);
        while let Some((_, one)) = all.as_mut().map_or(Ok(None), |all| all.open_chunk_iterator(end))? {
            end = Some(one.end);
            let id = need(one.reader().open_chunk(0)?)?.reader().r_u32()?;
            let data = need(one.reader().open_chunk(1)?)?;
            let mut r = data.reader();
            let name = r.r_string_z()?;
            let [x, y, z] = r.r_floats()?;
            let flags = r.r_u32()?;
            drafts.push(Draft { cell: r.r_u32()?, crossing: r.r_u16()?, ..Draft::new(id, name, Vec3::new(x, y, z), flags) });
        }
        if let Some(links) = r.open_chunk(2)? {
            let mut r = links.reader();
            while !r.eof() {
                let from = r.r_u32()?;
                for _ in 0..r.r_u32()? {
                    let link = Link { to: r.r_u32()?, weight: r.r_float()? };
                    if let Some(from) = drafts.iter_mut().find(|d| d.id == from) {
                        from.links.push(link);
                    }
                }
            }
        }
        Ok(finish(drafts))
    }

    fn save(&self, w: &mut Writer) -> Result<(), Error> {
        w.w_chunk(0, &(self.points.len() as u32).to_le_bytes())?;
        w.open_chunk(1)?;
        for (i, ((point, more), name)) in self.points.iter().zip(&self.more).zip(&self._names).enumerate() {
            w.open_chunk(i as u32)?;
            w.w_chunk(0, &point.id.to_le_bytes())?;
            w.open_chunk(1)?;
            w.w_string_z(name.to_bytes())?;
            for x in [point.position.x, point.position.y, point.position.z] {
                w.w_float(x)?;
            }
            w.w_u32(more.flags)?;
            w.w_u32(point.cell)?;
            w.w_u16(more.crossing)?;
            w.close_chunk()?;
            w.close_chunk()?;
        }
        w.close_chunk()?;
        w.open_chunk(2)?;
        for point in self.points.iter().filter(|p| p.link_count != 0) {
            w.w_u32(point.id)?;
            w.w_u32(point.link_count)?;
            for link in &self.links[point.first_link as usize..][..point.link_count as usize] {
                w.w_u32(link.to)?;
                w.w_float(link.weight)?;
            }
        }
        w.close_chunk()
    }

    /// From a file of the SDK for one level, whose points only have places. Or why not
    fn read_fragment(map: &Map, level: u32, r: &mut Reader) -> Result<Box<Self>, String> {
        let short = |_| "cut short";
        r.find_chunk(CHUNK_POINTS).ok_or("no points chunk")?;
        let count = r.r_u16().map_err(short)?;
        let mut drafts = Vec::new();
        for id in 0..count.into() {
            let [x, y, z] = r.r_floats().map_err(short)?;
            let flags = r.r_u32().map_err(short)?;
            let mut draft = Draft::new(id, r.r_string_z().map_err(short)?, Vec3::new(x, y, z), flags);
            if !draft.approach(map, level) {
                return Err("the level has no game vertices".into());
            }
            drafts.push(draft);
        }
        r.find_chunk(CHUNK_LINKS).ok_or("no links chunk")?;
        for _ in 0..r.r_u16().map_err(short)? {
            let (from, to) = (r.r_u16().map_err(short)?, r.r_u16().map_err(short)?);
            let weight = r.r_float().map_err(short)?;
            if from >= count || to >= count {
                return Err(format!("link {from} -> {to} names a point past the last one ({count})"));
            }
            drafts[from as usize].links.push(Link { weight, to: to.into() });
        }
        Ok(finish(drafts))
    }

    /// A section of `patrol_paths.ltx`. `level`: the one that it names, if it does. Or why not
    fn read_config(section: &Sect, map: &Map, level: Option<&Level>) -> Result<Box<Self>, String> {
        let points = section.line(b"points").ok_or("missing key 'points'")?;
        let names = parts(points.second.text());
        let mut drafts = Vec::new();
        for (id, name) in names.iter().enumerate() {
            log(&format!("[PP] Reading point {}", show(name)));
            drafts.push(config_point(section, name, id as u32, map, level)?);
        }
        for (from, name) in names.iter().enumerate() {
            log(&format!("[PP] Linking point for {}", show(name)));
            let Some(links) = section.line(&[name, b":links".as_slice()].concat()) else { continue };
            for link in parts(links.second.text()) {
                let text = show(&link);
                log(&format!("[PP] Linking {text}"));
                let (target, weight) = config_link(&link).ok_or_else(|| format!("link '{text}': expected <point>(<probability>)"))?;
                let to = names.iter().position(|n| n == target)
                    .ok_or_else(|| format!("link '{text}': point '{}' is not in 'points'", show(target)))?;
                drafts[from].links.push(Link { weight, to: to as u32 });
                log(&format!("[PP] Linked {to} to {from} with a probability of {weight:.6}"));
            }
        }
        Ok(finish(drafts))
    }
}

fn need<T>(there: Option<T>) -> Result<T, Error> {
    there.ok_or(Error::OutOfBounds)
}

/// The parts of a list with commas
fn parts(list: &[u8]) -> Vec<Vec<u8>> {
    let mut all = Vec::new();
    text::split(list, b",", |part| all.push(part.to_vec()));
    all
}

fn config_point(section: &Sect, point: &[u8], id: u32, map: &Map, level: Option<&Level>) -> Result<Draft, String> {
    let line = |key: &[u8]| section.line(&[point, b":", key].concat()).map(|line| line.second.text());
    let missing = |key: &str| format!("point {}: missing key {key}", show(point));
    let name = line(b"name").ok_or_else(|| missing("'name'"))?;
    let mut v = [0.0; 3];
    num::scan_floats(line(b"position").ok_or_else(|| missing("'position'"))?, &mut v);
    let mut draft = Draft::new(id, name, Vec3::new(v[0], v[1], v[2]), 0);
    if let (Some(cell), Some(crossing)) = (line(b"level_vertex_id"), line(b"game_vertex_id")) {
        (draft.cell, draft.crossing) = (num::atoi(cell) as u32, num::atoi(crossing) as u16);
    } else {
        let level = level.ok_or_else(|| missing("'level_vertex_id' or 'game_vertex_id' (section has no 'level')"))?;
        if !draft.approach(map, level.id.into()) {
            return Err(format!("point {}: level '{}' has no game vertices", show(point), show(level.name.to_bytes())));
        }
    }
    if let Some(flags) = line(b"flags") {
        draft.flags = num::atoi(flags) as u32;
    }
    Ok(draft)
}

/// The first `name(number)` in a text
fn config_link(link: &[u8]) -> Option<(&[u8], f32)> {
    let is_word = |c: &u8| c.is_ascii_alphanumeric() || *c == b'_';
    link.iter().enumerate().filter(|(_, c)| **c == b'(').find_map(|(at, _)| {
        let from = link[..at].iter().rposition(|c| !is_word(c)).map_or(0, |last| last + 1);
        let rest = &link[at + 1..];
        let digits = rest.iter().position(|c| !c.is_ascii_digit()).unwrap_or(rest.len());
        (from != at && digits != 0 && rest.get(digits) == Some(&b')')).then(|| (&link[from..at], num::strtof(&rest[..digits]).map_or(0.0, |n| n.0)))
    })
}

struct Entry {
    way: Box<Way>,
    /// Of `all.spawn` itself, not of a mod
    compiled: bool,
}

/// `CPatrolPathStorage`: all paths by their names
#[derive(Default)]
pub struct Paths {
    all: BTreeMap<Vec<u8>, Entry>,
    /// Scripts took these away, but someone may walk there still.
    _removed: Vec<Box<Way>>,
}

impl Paths {
    pub const fn new() -> Self {
        Paths { all: BTreeMap::new(), _removed: Vec::new() }
    }

    pub fn find(&self, name: &[u8]) -> Option<&Way> {
        self.all.get(name).map(|e| &*e.way)
    }
    pub fn find_mut(&mut self, name: &[u8]) -> Option<&mut Way> {
        self.all.get_mut(name).map(|e| &mut *e.way)
    }

    /// The path, whose points then have cells if they are on the level that is played
    pub fn find_mended(&mut self, name: &[u8], is_here: bool, here: Option<&Here>) -> Option<&Way> {
        let way = self.find_mut(name)?;
        if let Some(here) = here {
            way.mend(name, is_here, here);
        }
        Some(way)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&[u8], &Way)> {
        self.all.iter().map(|(name, e)| (&name[..], &*e.way))
    }

    fn add(&mut self, name: Vec<u8>, way: Box<Way>, compiled: bool) {
        self.all.entry(name).or_insert(Entry { way, compiled });
    }

    /// From chunk 3 of an `all.spawn`
    pub fn read(data: &[u8]) -> Result<Self, Error> {
        let mut paths = Paths::new();
        let mut r = Reader::new(data)?;
        let count = need(r.open_chunk(0)?)?.reader().r_u32()?;
        if count == 0 {
            return Ok(paths);
        }
        let all = need(r.open_chunk(1)?)?;
        let mut all = all.reader();
        for i in 0..count {
            let one = need(all.open_chunk(i)?)?;
            let name = need(one.reader().open_chunk(0)?)?.reader().r_string_z()?.to_vec();
            let way = Way::read(&mut need(one.reader().open_chunk(1)?)?.reader())?;
            paths.add(name, way, true);
        }
        Ok(paths)
    }

    pub fn save(&self, w: &mut Writer) -> Result<(), Error> {
        w.w_chunk(0, &(self.all.len() as u32).to_le_bytes())?;
        w.open_chunk(1)?;
        for (i, (name, entry)) in self.all.iter().enumerate() {
            w.open_chunk(i as u32)?;
            w.open_chunk(0)?;
            w.w_string_z(name)?;
            w.close_chunk()?;
            w.open_chunk(1)?;
            entry.way.save(w)?;
            w.close_chunk()?;
            w.close_chunk()?;
        }
        w.close_chunk()
    }

    /// The paths of a file of the SDK for one level. `source`: its name for the log. How many cannot be used
    pub fn read_fragment(data: &[u8], map: &Map, level: u32, source: &str) -> (Self, u32) {
        let (mut paths, mut skipped) = (Paths::new(), 0);
        let chunk = Reader::new(data).and_then(|mut r| r.open_chunk(PATHS)).unwrap_or(None);
        let Some(chunk) = chunk else { return (paths, 0) };
        let (mut all, mut end) = (chunk.reader(), None);
        while let Ok(Some((id, one))) = all.open_chunk_iterator(end) {
            end = Some(one.end);
            if let Err(why) = paths.take_fragment(&mut one.reader(), map, level) {
                skipped += 1;
                let which = why.0.map_or_else(|| format!("#{}", id as i32), |name| show(&name));
                log(&format!("! [spawn_overlays] spawns\\{source} path {which}: {}, skipped", why.1));
            }
        }
        (paths, skipped)
    }

    /// Or the name, if it has one, and why not
    fn take_fragment(&mut self, r: &mut Reader, map: &Map, level: u32) -> Result<(), (Option<Vec<u8>>, String)> {
        let name = r.find_chunk(CHUNK_NAME).and_then(|_| r.r_string_z().ok()).ok_or((None, "no name".to_string()))?.to_vec();
        if r.find_chunk(CHUNK_VERSION).is_none() || r.r_u16() != Ok(VERSION) {
            return Err((Some(name), format!("not a version {VERSION} way object")));
        }
        if self.all.contains_key(&name) {
            return Err((Some(name), "named twice in the file".into()));
        }
        match Way::read_fragment(map, level, r) {
            Ok(way) => self.add(name, way, false),
            Err(why) => return Err((Some(name), cut(why))),
        }
        Ok(())
    }

    /// The paths of `patrol_paths.ltx`, whose whole name this is. Only one that names its level may take the place of
    /// another.
    pub fn read_config(&mut self, file: &[u8], map: &Map) {
        let config = Config::of_file(file);
        log(&format!("[PP] {} initialized", show(file)));
        let mut with_level = 0;
        for section in config.sections() {
            let name = section.name.text();
            log(&format!("[PP] Reading section {}", show(name)));
            let level_line = section.line(b"level");
            let source = level_line.or_else(|| section.line(b"points")).filter(|l| !l.filename.c_text().is_null());
            let of = format!("{} [{}]", source.map_or("patrol_paths.ltx".into(), |l| show(l.filename.text())), show(name));
            match self.take_config(section, level_line.map(|l| l.second.text()), map, &of) {
                Ok(()) => with_level += level_line.is_some() as u32,
                Err((mark, why)) => log(&format!("{mark} [spawn_overlays] {of}: {why}, skipped")),
            }
        }
        log("[PP] Done reading patrol paths from configs");
        if with_level != 0 {
            log(&format!("* [spawn_overlays] paths: +{with_level} from patrol_paths.ltx 'level =' sections"));
        }
    }

    fn take_config(&mut self, section: &Sect, level: Option<&[u8]>, map: &Map, of: &str) -> Result<(), (char, String)> {
        let name = section.name.text();
        let level = match level {
            None => None,
            Some(b"") => return Err(('!', "'level' is empty".into())),
            Some(name) => Some(map.level(name).ok_or_else(|| ('-', format!("level '{}' is not installed", show(name))))?),
        };
        let is_known = self.all.contains_key(name);
        if is_known && level.is_none() {
            return Err(('!', "a compiled path has this name".into()));
        }
        let way = Way::read_config(section, map, level).map_err(|why| ('!', cut(why)))?;
        if is_known {
            log(&format!("* [spawn_overlays] {of}: replaces the compiled path of that name"));
            self.erase(name);
        }
        self.add(name.to_vec(), way, false);
        Ok(())
    }

    // ---- changes ----

    /// The level is there: finds the cells of the points on it that are rough.
    pub fn resolve(&mut self, here: &Here) {
        let mut count = 0;
        let mut cells = None;
        for way in self.all.values_mut().map(|e| &mut *e.way) {
            for ((point, more), name) in way.points.iter_mut().zip(&mut way.more).zip(&way._names) {
                count += (here.resolve(point, more, name) || here.resolve_beside(point, more, &mut cells)) as u32;
            }
        }
        if count != 0 {
            let name = here.map.level_of_id(here.id).map_or(String::new(), |l| show(l.name.to_bytes()));
            log(&format!("* [spawn_overlays] patrol paths: {count} points snapped to the AI map of {name}"));
        }
    }

    /// The level was built anew: its points find their places again once it is there.
    pub fn loosen(&mut self, map: &Map, level: u32) {
        let count: u32 = self.all.values_mut().map(|e| e.way.loosen(map, level)).sum();
        let name = map.level_of_id(level).map_or(String::new(), |l| show(l.name.to_bytes()));
        log(&format!("* [spawn_overlays] patrol paths: {count} points on {name} will be re-snapped to its new AI map"));
    }

    /// Takes those whose names are not here yet out of `from`. Their names
    pub fn merge(&mut self, from: &mut Paths) -> Vec<Vec<u8>> {
        let (known, new) = core::mem::take(&mut from.all).into_iter().partition(|(name, _)| self.all.contains_key(name));
        from.all = known;
        let new: BTreeMap<Vec<u8>, Entry> = new;
        let names = new.keys().cloned().collect();
        self.all.extend(new.into_iter().map(|(name, e)| (name, Entry { compiled: false, ..e })));
        names
    }

    pub fn len(&self) -> u32 {
        self.all.len() as u32
    }

    pub fn erase(&mut self, name: &[u8]) {
        self.all.remove(name);
    }

    /// For scripts, while the game runs
    pub fn remove(&mut self, name: &[u8]) {
        self._removed.extend(self.all.remove(name).map(|e| e.way));
    }

    /// Those on a level. `only_compiled`: leaves those of mods. How many are gone
    pub fn erase_level(&mut self, map: &Map, level: u32, only_compiled: bool) -> u32 {
        let before = self.all.len();
        self.all.retain(|_, e| only_compiled && !e.compiled || !e.way.is_on_level(map, level));
        (before - self.all.len()) as u32
    }
}
