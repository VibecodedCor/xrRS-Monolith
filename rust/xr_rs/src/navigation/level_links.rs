//! The ways between levels that mods add and cut: `[graph_links]` and `[graph_unlinks]` of `spawn_overlays.ltx`.
//! Port of `apply_links` and `apply_unlinks` of `src/xrGame/spawn_overlays.cpp`.

use super::graph_builder::Builder;
use crate::configs::{Item, Sect};
use crate::math::Vec3;
use crate::spawned::rules::endpoint;

/// The file that a line is from if it does not say so
const OVERLAY_FILE: &[u8] = b"spawn_overlays.ltx";

/// Why a line does nothing
enum Skip {
    Because(Vec<u8>),
    /// These levels are not installed
    NoLevels(Vec<Vec<u8>>),
}

fn because(reason: impl Into<String>) -> Skip {
    Skip::Because(reason.into().into_bytes())
}

/// What becomes of a line that is good: edges added or cut, and what the log says of it, before the file's name
struct Done {
    count: u32,
    text: Vec<u8>,
}

struct End<'a> {
    level: &'a [u8],
    point: Option<Vec3>,
}

impl End<'_> {
    fn read(text: Option<&[u8]>) -> Option<End<'_>> {
        let (level, point) = endpoint(text?)?;
        Some(End { level, point: point.map(|[x, y, z]| Vec3::new(x, y, z)) })
    }
}

struct Links<'a> {
    graph: &'a mut Builder,
    /// The number of a level by its name
    level: &'a dyn Fn(&[u8]) -> Option<u8>,
    /// How far a vertex may be from the place that a line names
    tolerance: f32,
    changed: bool,
}

/// Log lines may have names in any encoding
fn join(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

fn numbered(level: &[u8], vertex: u32) -> Vec<u8> {
    join(&[level, format!("({vertex})").as_bytes()])
}

impl Links<'_> {
    fn vertex(&self, end: &End, point: Vec3) -> Result<u32, Skip> {
        let Some(level) = (self.level)(end.level) else { return Err(Skip::NoLevels(vec![end.level.into()])) };
        match self.graph.find(level, point) {
            Some((id, distance)) if distance <= self.tolerance => Ok(id),
            Some((_, distance)) => {
                let Vec3 { x, y, z } = point;
                let place = format!("' within {:.1} m of [{x:.1},{y:.1},{z:.1}] (nearest {distance:.1} m away)", self.tolerance);
                Err(Skip::Because(join(&[b"no vertex of '", end.level, place.as_bytes()])))
            }
            None => Err(Skip::Because(join(&[b"level '", end.level, b"' has no vertices"]))),
        }
    }

    fn vertices(&self, a: &End, b: &End, points: (Vec3, Vec3)) -> Result<(u32, u32), Skip> {
        match (self.vertex(a, points.0), self.vertex(b, points.1)) {
            (Ok(a), Ok(b)) => Ok((a, b)),
            (Err(Skip::NoLevels(a)), Err(Skip::NoLevels(b))) => Err(Skip::NoLevels([a, b].concat())),
            // A missing level says more than anything else.
            (Err(a @ Skip::NoLevels(_)), _) => Err(a),
            (_, Err(b @ Skip::NoLevels(_))) => Err(b),
            (Err(a), _) => Err(a),
            (_, Err(b)) => Err(b),
        }
    }

    fn add_edge(&mut self, from: u32, to: u32) -> Result<(), Skip> {
        let distance = self.graph.game_point(from).distance_to(self.graph.game_point(to));
        if !self.graph.add_edge(from, to, distance) {
            return Err(because(format!("vertex {from} already has 255 edges")));
        }
        self.changed = true;
        Ok(())
    }

    fn add(&mut self, key: Option<&[u8]>, value: Option<&[u8]>) -> Result<Done, Skip> {
        let (Some(a @ End { point: Some(at), .. }), Some(b @ End { point: Some(bt), .. })) = (End::read(key), End::read(value)) else {
            return Err(because("expected 'level:x,y,z = level:x,y,z'"));
        };
        let (from, to) = self.vertices(&a, &b, (at, bt))?;
        if from == to {
            return Err(because(format!("both endpoints resolve to vertex {from}")));
        }
        let had = (self.graph.has_edge(from, to), self.graph.has_edge(to, from));
        let mut text = join(&[&numbered(a.level, from), b" <-> ", &numbered(b.level, to)]);
        if had == (true, true) {
            text.extend(b" already linked");
            return Ok(Done { count: 0, text });
        }
        if !had.0 {
            self.add_edge(from, to)?;
        }
        if !had.1 {
            if let Err(full) = self.add_edge(to, from) {
                if !had.0 {
                    self.graph.remove_edge(from, to);
                }
                return Err(full);
            }
        }
        let distance = self.graph.game_point(from).distance_to(self.graph.game_point(to));
        text.extend(format!(" d={distance:.1}").bytes());
        Ok(Done { count: !had.0 as u32 + !had.1 as u32, text })
    }

    fn cut(&mut self, key: Option<&[u8]>, value: Option<&[u8]>) -> Result<Done, Skip> {
        let (a, b) = match (End::read(key), End::read(value)) {
            (Some(a), Some(b)) if a.point.is_some() == b.point.is_some() => (a, b),
            _ => return Err(because("expected 'level = level' or 'level:x,y,z = level:x,y,z'")),
        };
        let (count, text) = if let (Some(at), Some(bt)) = (a.point, b.point) {
            let (from, to) = self.vertices(&a, &b, (at, bt))?;
            let count = self.graph.remove_edge(from, to) + self.graph.remove_edge(to, from);
            (count, join(&[&numbered(a.level, from), b" <-> ", &numbered(b.level, to)]))
        } else {
            let (from, to) = match ((self.level)(a.level), (self.level)(b.level)) {
                (Some(from), Some(to)) => (from, to),
                (from, to) => {
                    let missing = [(from, a.level), (to, b.level)];
                    return Err(Skip::NoLevels(missing.iter().filter(|m| m.0.is_none()).map(|m| m.1.into()).collect()));
                }
            };
            if from == to {
                return Err(because(
                    "both sides are the same level; that would remove every edge on it, use points to remove one edge",
                ));
            }
            (self.graph.remove_level_edges(from, to), join(&[a.level, b" <-> ", b.level]))
        };
        self.changed |= count != 0;
        Ok(Done { count, text: join(&[&text, format!(" removed {count} edges").as_bytes()]) })
    }

    /// All lines of a section, how many edges they added or cut
    fn section(&mut self, section: &Sect, cut: bool, log: &mut dyn FnMut(Vec<u8>)) -> u32 {
        let name = section.name.text();
        let mut count = 0;
        for line in section.lines() {
            let text = |s: &crate::configs::SharedStr| (!s.c_text().is_null()).then(|| s.text().to_vec());
            let (key, value) = (text(&line.first), text(&line.second));
            let done = if cut { self.cut(key.as_deref(), value.as_deref()) } else { self.add(key.as_deref(), value.as_deref()) };
            let source = source(line);
            let key = key.unwrap_or_default();
            log(match done {
                Ok(done) => {
                    count += done.count;
                    join(&[b"* [spawn_overlays] ", name, b": ", &done.text, b" (", source, b")"])
                }
                Err(Skip::Because(reason)) => join(&[b"! [spawn_overlays] ", source, b" [", name, b"] ", &key, b": ", &reason]),
                Err(Skip::NoLevels(levels)) => {
                    let before = [b"- [spawn_overlays] ", source, b" [", name, b"] ", &key, b": level"].concat();
                    match &levels[..] {
                        [a, b] => join(&[&before, b"s '", a, b"' and '", b, b"' are not installed, skipped"]),
                        _ => join(&[&before, b" '", &levels[0], b"' is not installed, skipped"]),
                    }
                }
            });
        }
        count
    }
}

fn source(line: &Item) -> &[u8] {
    if line.filename.c_text().is_null() { OVERLAY_FILE } else { line.filename.text() }
}

/// Adds the edges of a section `[graph_links]` to the graph, or cuts those of `[graph_unlinks]`. `level` knows the number of a
/// level. Returns how many, and whether the graph is another one now.
pub fn change(graph: &mut Builder, section: &Sect, cut: bool, tolerance: f32, level: &dyn Fn(&[u8]) -> Option<u8>, log: &dyn Fn(&[u8])) -> (u32, bool) {
    let mut links = Links { graph, level, tolerance, changed: false };
    let count = links.section(section, cut, &mut |text| log(&text));
    (count, links.changed)
}

/// For `oracle/level_links`.
///
/// # Safety
/// `graph` comes from `xr_rs_graph_new` and nobody else uses it now. `section` belongs to a live config. The functions
/// get back `ctx`; `level` returns the number of a level of the graph or -1.
#[cfg(not(windows))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_graph_links(
    graph: &mut Builder,
    section: &Sect,
    cut: i32,
    tolerance: f32,
    changed: &mut i32,
    ctx: *const std::ffi::c_void,
    level: unsafe extern "C" fn(ctx: *const std::ffi::c_void, name: *const std::ffi::c_char) -> i32,
    log: unsafe extern "C" fn(text: *const std::ffi::c_char),
) -> u32 {
    use std::ffi::CString;
    let number = |name: &[u8]| u8::try_from(unsafe { level(ctx, CString::new(name).ok()?.as_ptr()) }).ok();
    let say = |text: &[u8]| {
        if let Ok(text) = CString::new(text) {
            unsafe { log(text.as_ptr()) };
        }
    };
    let (count, other) = self::change(graph, section, cut != 0, tolerance, &number, &say);
    *changed = other as i32;
    count
}
