//! Where an NPC may go. A level has zones (`CSpaceRestrictor`) made of spheres and boxes, and an NPC
//! has two lists of their names: it stays in the zones of one and out of those of the other. The
//! cells on the edge of a zone are its border; path searches close them. Ported from
//! `src/xrGame/space_restrict*.cpp`.
//!
//! This is the geometry and the work on lists of names. `zones.rs` knows which zones and which NPCs there
//! are.

use super::level_graph::LevelGraph;
use crate::collide_form::{corners, sides, Zone, ZoneShape};
use crate::math::{scalar, Matrix, Plane, Sphere, Vec3, EPS_L};

/// The sides of a box of a zone, facing outwards.
pub type Sides = [Plane; 6];

/// `CSpaceRestrictor::prepare`: the spheres and boxes of a zone at their place on the level.
pub fn place_shapes(place: &Matrix, shapes: &[ZoneShape], mut sphere: impl FnMut(Sphere), mut cuboid: impl FnMut(Sides)) {
    for shape in shapes {
        match shape.get() {
            Some(Zone::Sphere(s)) => sphere(Sphere { p: place.transform_tiny(s.p), r: s.r }),
            Some(Zone::Box(b)) => {
                let mut planes = Sides::default();
                planes.iter_mut().zip(sides(&corners(&place.mul_43(&b.place)))).for_each(|(to, side)| *to = side);
                cuboid(planes);
            }
            None => {}
        }
    }
}

/// The volume of one zone.
#[derive(Clone, Copy)]
pub struct Volume<'a> {
    /// Around all of it.
    pub bounds: Sphere,
    pub spheres: &'a [Sphere],
    pub boxes: &'a [Sides],
}

impl Volume<'_> {
    /// `CSpaceRestrictor::inside`: does a sphere touch the zone?
    pub fn touches(&self, s: &Sphere) -> bool {
        let in_box = |sides: &Sides| !sides.iter().any(|side| side.classify(s.p) > s.r);
        self.bounds.intersect_sphere(s) && (self.spheres.iter().any(|own| s.intersect_sphere(own)) || self.boxes.iter().any(in_box))
    }
}

/// One item of a list of zones.
#[derive(Clone, Copy)]
pub enum Member<'a> {
    Zone(Volume<'a>),
    /// The zone is not on the level (yet). C++ then takes every place to be inside.
    Missing,
}

impl Member<'_> {
    pub fn touches(&self, s: &Sphere) -> bool {
        match self {
            Member::Zone(volume) => volume.touches(s),
            Member::Missing => true,
        }
    }
}

/// The zones of an area.
pub trait Zones: Copy {
    /// Does a sphere touch any of them?
    fn any_touches(&self, s: &Sphere) -> bool;
    /// The same for several spheres: do all of them, or does at least one? They are only worked out if
    /// there is a zone near them.
    fn any_touches_part<const N: usize>(&self, _near: Near, spheres: impl FnOnce() -> [Sphere; N], part: Part) -> bool {
        part.of(spheres(), |s| self.any_touches(s))
    }
}

/// Where some spheres are, seen from above. Most zones are too far away for all of them.
#[derive(Clone, Copy)]
pub struct Near {
    x: f32,
    z: f32,
    reach: f32,
}

impl Near {
    /// `reach`: the farthest that a sphere gets from the middle. A little is added, so that rounding never matters.
    pub fn new(middle: Vec3, reach: f32) -> Near {
        Near { x: middle.x, z: middle.z, reach: reach + 0.1 }
    }
    /// False only if none of the spheres touches this one.
    #[inline(always)]
    pub fn may_touch(&self, s: &Sphere) -> bool {
        let (x, z, r) = (s.p.x - self.x, s.p.z - self.z, s.r + self.reach);
        x * x + z * z <= r * r || s.r < 0.0
    }
}

/// Finds out for each of a few spheres whether it touches any of many zones, which come one by one.
pub struct Touched<const N: usize> {
    pub spheres: [Sphere; N],
    part: Part,
    /// Bits of the spheres that are still to be tested
    open: u32,
}

impl<const N: usize> Touched<N> {
    /// `bounds`: around all zones. A sphere outside of it touches none of them.
    pub fn new(spheres: [Sphere; N], part: Part, bounds: Option<&Sphere>) -> Result<Self, bool> {
        let is_open = |s: &Sphere| bounds.is_none_or(|b| b.intersect_sphere(s));
        let open = spheres.iter().enumerate().fold(0, |bits, (i, s)| bits | (is_open(s) as u32) << i);
        let settled = if part == Part::All { open != (1 << N) - 1 } else { open == 0 };
        if settled { Err(false) } else { Ok(Touched { spheres, part, open }) }
    }
    /// True once the answer is yes.
    pub fn add(&mut self, zone: &Member) -> bool {
        for (i, s) in self.spheres.iter().enumerate() {
            if self.open & 1 << i != 0 && zone.touches(s) {
                self.open &= !(1 << i);
                if self.part == Part::Any || self.open == 0 {
                    return true;
                }
            }
        }
        false
    }
}

impl<'a, M: Copy + Into<Member<'a>>> Zones for &[M] {
    fn any_touches(&self, s: &Sphere) -> bool {
        self.iter().any(|&m| m.into().touches(s))
    }
}

/// `CSpaceRestrictionBase`: one zone or several together.
#[derive(Clone, Copy)]
pub struct Area<Z> {
    pub zones: Z,
}

/// How much of a cell has to be inside.
#[derive(Clone, Copy, PartialEq)]
pub enum Part {
    All,
    Any,
}

impl Part {
    fn of<const N: usize>(self, spheres: [Sphere; N], is_inside: impl Fn(&Sphere) -> bool) -> bool {
        match self {
            Part::All => spheres.iter().all(is_inside),
            Part::Any => spheres.iter().any(is_inside),
        }
    }
    fn other(self) -> Part {
        match self {
            Part::All => Part::Any,
            Part::Any => Part::All,
        }
    }
}

/// `offset` in the C++: how far the corners of a cell are from its middle.
fn half_cell(graph: &LevelGraph) -> f32 {
    graph.header.cell_size * 0.5 - EPS_L
}

/// The four corners and the middle of a cell.
fn places(graph: &LevelGraph, id: u32) -> [Vec3; 5] {
    let (floor, half) = (graph.floor(&graph.vertex(id)), half_cell(graph));
    let middle = floor.middle;
    let corner = |x: f32, z: f32| Vec3::new(x, floor.y(x, z), z);
    [
        corner(middle.x + half, middle.z + half),
        corner(middle.x + half, middle.z - half),
        corner(middle.x - half, middle.z + half),
        corner(middle.x - half, middle.z - half),
        middle,
    ]
}

impl<Z: Zones> Area<Z> {
    /// `inside(sphere)`
    pub fn touches(&self, s: &Sphere) -> bool {
        self.zones.any_touches(s)
    }

    /// `inside(level_vertex_id, partially_inside, radius)`
    pub fn has(&self, graph: &LevelGraph, id: u32, part: Part, radius: f32) -> bool {
        // The corners are half a cell from the middle in both directions: 1.5 is more than the diagonal.
        let near = Near::new(graph.position(id), graph.header.cell_size * 0.5 * 1.5 + radius);
        self.zones.any_touches_part(near, || places(graph, id).map(|p| Sphere { p, r: radius }), part)
    }

    fn has_cell(&self, graph: &LevelGraph, id: u32, part: Part) -> bool {
        self.has(graph, id, part, EPS_L)
    }

    /// Is a cell only partly inside?
    fn cuts(&self, graph: &LevelGraph, id: u32) -> bool {
        self.has_cell(graph, id, Part::Any) && !self.has_cell(graph, id, Part::All)
    }

    /// `CSpaceRestrictionBridge::on_border` for a place in the column of cells `here`. `id`: its cell. That takes long to
    /// find, so it is only asked for if a border goes through the column.
    fn on_border(graph: &LevelGraph, border: &[u32], here: u32, id: impl FnOnce() -> u32) -> bool {
        let xz = |id: u32| graph.vertex(id).position().xz;
        // Not `partition_point`, which waits for each cell before it asks for the next one
        let (mut first, mut count) = (0, border.len());
        while count > 0 {
            let half = count / 2;
            if xz(border[first + half]) < here {
                first += half + 1;
                count -= half + 1;
                std::hint::black_box(());
            } else {
                count = half;
            }
        }
        let mut column = border[first..].iter().take_while(|&&other| xz(other) == here).peekable();
        if column.peek().is_none() {
            return false;
        }
        let id = id();
        column.any(|&other| other == id)
    }

    /// `CSpaceRestrictionBridge::out_of_border` for a place in the cell `id`.
    fn is_below_or_above(&self, graph: &LevelGraph, id: u32, place: Vec3) -> bool {
        let y = graph.plane_y(&graph.vertex(id), place.x, place.z);
        !self.touches(&Sphere { p: Vec3::new(place.x, y, place.z), r: EPS_L })
    }
}

/// `process_borders`: C++ sorts by number and then by cell. The vertices of a level lie in the order
/// of their cells, so the second time changes nothing.
fn in_order(graph: &LevelGraph, mut border: Vec<u32>) -> Vec<u32> {
    border.sort_unstable();
    border.dedup();
    border.sort_by_key(|&id| graph.vertex(id).position().xz);
    border
}

/// `CSpaceRestrictionShape::build_border`: the cells on the edge of one zone.
pub fn border_of_zone(graph: &LevelGraph, area: &Area<impl Zones>, place: &Matrix, shapes: &[ZoneShape]) -> Vec<u32> {
    let mut border = Vec::new();
    for shape in shapes {
        let (from, to) = match shape.get() {
            Some(Zone::Sphere(s)) => {
                let around = Vec3::new(s.r, 0.0, s.r);
                // The place of the sphere is not turned with the zone. The box is only for the search.
                (s.p.sub(around).add(place.c), s.p.add(around).add(place.c))
            }
            Some(Zone::Box(b)) => {
                let (mut from, mut to) = (Vec3::splat(f32::MAX), Vec3::splat(-f32::MAX));
                for p in corners(&place.mul_43(&b.place)) {
                    from = Vec3::new(scalar::min(from.x, p.x), scalar::min(from.y, p.y), scalar::min(from.z, p.z));
                    to = Vec3::new(scalar::max(to.x, p.x), scalar::max(to.y, p.y), scalar::max(to.z, p.z));
                }
                (from, to)
            }
            None => continue,
        };
        let (first, last) = graph.vertices_between(from, to);
        border.extend((first..last).filter(|&id| area.cuts(graph, id)));
    }
    in_order(graph, border)
}

/// From `CSpaceRestrictionComposition::initialize`: a sphere around those of the zones.
pub fn around(spheres: &[Sphere]) -> Sphere {
    let Some(first) = spheres.first() else { return Sphere::default() };
    let (mut min, mut max) = (first.p.sub_s(first.r), first.p.add_s(first.r));
    for s in &spheres[1..] {
        let (low, high) = (s.p.sub_s(s.r), s.p.add_s(s.r));
        min = Vec3::new(scalar::min(min.x, low.x), scalar::min(min.y, low.y), scalar::min(min.z, low.z));
        max = Vec3::new(scalar::max(max.x, high.x), scalar::max(max.y, high.y), scalar::max(max.z, high.z));
    }
    // As in the C++: this is the middle only if the box begins at zero, so the sphere is larger than
    // it would have to be.
    let p = min.mad(max, 0.5);
    let reach = |s: &Sphere| p.distance_to(s.p) + s.r;
    let r = spheres[1..].iter().fold(reach(first), |r, s| scalar::max(r, reach(s)));
    Sphere { p, r: r + EPS_L }
}

/// From `CSpaceRestrictionComposition::initialize`: the border of several zones, from the borders of
/// each.
pub fn border_of_union(graph: &LevelGraph, area: &Area<impl Zones>, borders: &[u32]) -> Vec<u32> {
    in_order(graph, borders.iter().copied().filter(|&id| !area.has_cell(graph, id, Part::All)).collect())
}

/// `CSpaceRestriction`: where an NPC may go.
#[derive(Clone, Copy)]
pub struct Limits<Z> {
    /// It must stay in here.
    pub within: Option<Area<Z>>,
    /// It must not go in here.
    pub without: Option<Area<Z>>,
}

impl<Z: Zones> Limits<Z> {
    /// `inside(level_vertex_id, partially_inside)`
    fn has_cell(&self, graph: &LevelGraph, id: u32, part: Part) -> bool {
        self.within.is_none_or(|area| area.has_cell(graph, id, part))
            && !self.without.is_some_and(|area| area.has_cell(graph, id, part.other()))
    }

    /// Is a cell on the right side: wholly inside if `inside`, else wholly outside?
    fn is_clear(&self, graph: &LevelGraph, id: u32, inside: bool) -> bool {
        self.has_cell(graph, id, if inside { Part::All } else { Part::Any }) == inside
    }

    /// `accessible(level_vertex_id, radius)`
    pub fn allows_cell(&self, graph: &LevelGraph, id: u32, radius: f32) -> bool {
        self.within.is_none_or(|area| area.has(graph, id, Part::All, radius))
            && !self.without.is_some_and(|area| area.has(graph, id, Part::Any, radius))
    }

    /// `accessible(sphere)`. The borders are those of the two areas, and only asked for if they matter.
    pub fn allows<'b>(&self, graph: &LevelGraph, s: &Sphere, within_border: impl FnOnce() -> &'b [u32], without_border: impl FnOnce() -> &'b [u32]) -> bool {
        let Some(here) = graph.valid_xz(s.p) else { return false };
        if self.within.is_some_and(|area| !area.touches(s))
            || self.without.is_some_and(|area| area.touches(s))
        {
            return false;
        }
        if self.within.is_none() && self.without.is_none() {
            return true;
        }
        let found = std::cell::OnceCell::new();
        let id = || *found.get_or_init(|| graph.vertex_id(s.p));
        // Not over any cell: too far from every border, but also out of the area it must stay in
        self.within.is_none_or(|area| !Area::<Z>::on_border(graph, within_border(), here, id) && graph.valid(id()) && !area.is_below_or_above(graph, id(), s.p))
            && !(self.without.is_some() && Area::<Z>::on_border(graph, without_border(), here, id))
    }

    /// `merge_in_out_restrictions`: the border an NPC must not cross that has an area to stay in.
    pub fn border<'b>(&self, graph: &LevelGraph, within_border: impl FnOnce() -> &'b [u32], without_border: impl FnOnce() -> &'b [u32]) -> Vec<u32> {
        let mut border = within_border().to_vec();
        if let (Some(within), Some(without)) = (self.within, self.without) {
            border.retain(|&id| !without.has_cell(graph, id, Part::All));
            border.extend(without_border().iter().copied().filter(|&id| within.has_cell(graph, id, Part::Any)));
        }
        border.sort_unstable();
        border.dedup();
        border
    }

    /// `prepare_accessible_neighbour_border`: the cells of a border from which a step leads to the
    /// right side.
    pub fn exits(&self, graph: &LevelGraph, border: &[u32], inside: bool) -> Vec<u32> {
        let leads_out = |&id: &u32| links(graph, id).any(|to| self.is_clear(graph, to, inside));
        border.iter().copied().filter(leads_out).collect()
    }

    /// `accessible_nearest`: the cell and the place in it that are nearest to `position` and on the
    /// right side. `exits` is what the function above has found. The place can be missing only if
    /// `position` is no real place.
    pub fn nearest(&self, graph: &LevelGraph, exits: &[u32], position: Vec3, inside: bool) -> Option<(u32, Option<Vec3>)> {
        let how_far = |&id: &u32| graph.position(id).distance_to_sqr(position);
        let exit = first_nearest(exits.iter().copied(), how_far).filter(|&id| graph.valid(id))?;
        let id = first_nearest(links(graph, exit).filter(|&id| self.is_clear(graph, id, inside)), how_far)?;
        Some((id, first_nearest(places(graph, id).into_iter(), |p| p.distance_to(position))))
    }
}

/// The neighbours of a cell.
fn links<'g>(graph: &'g LevelGraph, id: u32) -> impl Iterator<Item = u32> + 'g {
    let vertex = graph.vertex(id);
    (0..4).map(move |i| vertex.link(i)).filter(|&id| graph.valid(id))
}

fn first_nearest<T>(items: impl Iterator<Item = T>, how_far: impl Fn(&T) -> f32) -> Option<T> {
    let (mut best, mut best_distance) = (None, f32::MAX);
    for item in items {
        let distance = how_far(&item);
        if distance < best_distance {
            (best, best_distance) = (Some(item), distance);
        }
    }
    best
}

// ---- lists of names ----------------------------------------------------------------------------

/// `_GetItemCount`: it stops at the first empty item after a comma.
fn count(list: &[u8]) -> usize {
    let (mut commas, mut from) = (0, 0);
    if list.is_empty() {
        return 0;
    }
    while let Some(at) = list[from..].iter().position(|&c| c == b',') {
        from += at + 1;
        commas += 1;
        if list.get(from) == Some(&b',') {
            break;
        }
    }
    commas + (from < list.len()) as usize
}

/// The items as `_GetItem` gives them, without spaces around them.
pub(super) fn items(list: &[u8]) -> impl Iterator<Item = &[u8]> {
    let is_space = |c: &u8| *c <= b' ';
    list.split(|&c| c == b',').take(count(list)).map(move |item| {
        let from = item.iter().position(|c| !is_space(c)).unwrap_or(item.len());
        let to = item.iter().rposition(|c| !is_space(c)).map_or(from, |last| last + 1);
        &item[from..to]
    })
}

pub(super) fn has_item(list: &[u8], name: &[u8]) -> bool {
    items(list).any(|item| item == name)
}

/// `normalize_string`: the names of a list in the order of the alphabet, so that the same zones always
/// have the same list.
pub fn normalize(list: &[u8]) -> Vec<u8> {
    let mut names: Vec<&[u8]> = list.split(|&c| c == b',').collect();
    names.sort_unstable();
    names.join(&b',')
}

/// `join_restrictions`: the list with those of `more` that it does not have.
pub fn join(list: &[u8], more: &[u8]) -> Vec<u8> {
    let mut result = list.to_vec();
    let mut any = !list.is_empty();
    for name in items(more) {
        if !has_item(&result, name) {
            if any {
                result.push(b',');
            }
            result.extend_from_slice(name);
            any = true;
        }
    }
    result
}

/// `difference_restrictions`: the list without those of `less`.
pub fn without(list: &[u8], less: &[u8]) -> Vec<u8> {
    items(list).filter(|name| !has_item(less, name)).collect::<Vec<_>>().join(&b',')
}

/// `try_remove_string`: the list without one name. `None` if it was not there.
pub fn remove(list: &[u8], name: &[u8]) -> Option<Vec<u8>> {
    let is_it = |item: &&[u8]| *item == name;
    items(list).any(|item| is_it(&item)).then(|| items(list).filter(|item| !is_it(item)).collect::<Vec<_>>().join(&b','))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(normalize(b"b,a,c"), b"a,b,c");
        assert_eq!(normalize(b"one"), b"one");
        assert_eq!(join(b"", b"a, b"), b"a,b");
        assert_eq!(join(b"a,b", b"b,c"), b"a,b,c");
        assert_eq!(without(b"a,b,c", b"b"), b"a,c");
        assert_eq!(without(b"a", b"a"), b"");
        assert_eq!(remove(b"a,b,c", b"a").unwrap(), b"b,c");
        assert_eq!(remove(b"a,b", b"c"), None);
        assert_eq!([count(b""), count(b"a"), count(b"a,"), count(b"a,b"), count(b"a,,b,c")], [0, 1, 1, 2, 2]);
    }

    #[test]
    fn a_turned_box() {
        let mut found = Vec::new();
        place_shapes(&Matrix::rotate_y(0.7), &[], |_| {}, |b| found.push(b));
        assert!(found.is_empty());
        let one = Sphere { p: Vec3::new(1.0, 0.0, 0.0), r: 1.0 };
        let zone = Volume { bounds: one, spheres: &[one], boxes: &[] };
        let at = |x| Sphere { p: Vec3::new(x, 0.0, 0.0), r: 0.5 };
        assert!(zone.touches(&at(2.25)) && !zone.touches(&at(2.5)));
        let around = around(&[at(0.0), at(4.0)]);
        assert!([at(0.0), at(4.0)].iter().all(|s| around.contains_sphere(s)));
    }
}
