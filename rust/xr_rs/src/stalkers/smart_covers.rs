//! Smart covers: places like a window or a wall with loopholes, which scripts describe in tables. What such a cover is
//! made of (`smart_cover::description`, `loophole`, `action` and `transitions::action`), and which loopholes of it the cover
//! of a level has (`cover`).
//!
//! [`cover_tables`](super::cover_tables) reads the tables. After that nothing changes, and other threads may look too. Which
//! covers a level has is in [`level_covers`](super::level_covers), and how a stalker gets from one loophole to the next in
//! [`routes`](super::routes).

use crate::configs::StrValue;
use crate::math::random::Random;
use crate::math::scalar::deg2rad;
use crate::math::{Matrix, Vec3, EPS_L};
use crate::navigation::search::{BinaryHeap, Problem, Search};
use crate::navigation::steering;
use crate::rules::smart_covers as rules;
use core::ffi::{c_char, c_void};
use std::rc::Rc;

/// A shared string of the engine, by the address of its entry in the store. There is one entry for each text, and it
/// stays for as long as the game runs.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Name(*const c_void);

impl Name {
    /// The text with this entry, or none.
    pub fn of(entry: *const c_void) -> Name {
        Name(entry)
    }

    pub fn text(self) -> *const c_char {
        // SAFETY: entries of the store are complete and stay.
        unsafe { self.0.cast::<StrValue>().as_ref() }.map_or(core::ptr::null(), |entry| entry.text)
    }

    pub fn entry(self) -> *const c_void {
        self.0
    }

    /// How C++ says that a text is empty.
    pub const NONE: Name = Name(core::ptr::null());
}

/// A place in the ways of a cover: a loophole, or an action for the ways between those. The world outside has no name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stop {
    /// `<__ENTER__>`
    Enter,
    At(Name),
    /// `<__EXIT__>`
    Exit,
}

impl Stop {
    /// `transform_vertex(name, true)`
    pub fn from(name: Name) -> Stop {
        if name == Name::NONE { Stop::Enter } else { Stop::At(name) }
    }
    /// `transform_vertex(name, false)`
    pub fn to(name: Name) -> Stop {
        if name == Name::NONE { Stop::Exit } else { Stop::At(name) }
    }
}

/// A way to the stop with this number, and what belongs to it.
struct Way<T> {
    to: u32,
    cost: f32,
    with: T,
}

/// `CGraphAbstract`: stops and the ways from each, in the order in which they came.
struct Ways<T>(Vec<(Stop, Vec<Way<T>>)>);

impl<T> Default for Ways<T> {
    fn default() -> Self {
        Ways(Vec::new())
    }
}

impl<T: Default> Ways<T> {
    fn place(&self, stop: Stop) -> Option<usize> {
        self.0.iter().position(|(at, _)| *at == stop)
    }

    fn place_or_new(&mut self, stop: Stop) -> usize {
        self.place(stop).unwrap_or_else(|| {
            self.0.push((stop, Vec::new()));
            self.0.len() - 1
        })
    }

    /// Adds a way. Returns what belongs to the first one between these two, which is the only one that is ever found.
    fn add(&mut self, from: Stop, to: Stop, cost: f32) -> &mut T {
        let (from, to) = (self.place_or_new(from), self.place_or_new(to) as u32);
        let ways = &mut self.0[from].1;
        ways.push(Way { to, cost, with: T::default() });
        let first = ways.iter().position(|way| way.to == to).unwrap_or(0);
        &mut ways[first].with
    }

    fn find(&self, from: Stop, to: Stop) -> Option<&Way<T>> {
        let (from, to) = (self.place(from)?, self.place(to)? as u32);
        self.0[from].1.iter().find(|way| way.to == to)
    }
}

/// The search for the cheapest way through a cover.
struct Trip<'w, T> {
    ways: &'w Ways<T>,
    from: u32,
    to: u32,
    at: u32,
}

impl<T> Problem<f32> for Trip<'_, T> {
    fn start(&mut self) -> u32 {
        self.from
    }
    fn estimate(&self, _: u32) -> f32 {
        0.0
    }
    fn is_goal(&mut self, id: u32) -> bool {
        self.at = id;
        id == self.to
    }
    fn is_limit_reached(&self, _: u32, _: u32, best: f32) -> bool {
        best >= u32::MAX as f32
    }
    fn neighbours(&self) -> u32 {
        self.ways.0[self.at as usize].1.len() as u32
    }
    fn neighbour(&mut self, i: u32) -> Option<u32> {
        Some(self.ways.0[self.at as usize].1[i as usize].to)
    }
    fn cost(&self, i: u32) -> f32 {
        self.ways.0[self.at as usize].1[i as usize].cost
    }
}

/// What a table says first about a loophole.
pub struct Outline {
    pub name: Name,
    pub place: Vec3,
    pub direction: Vec3,
    pub danger_direction: Vec3,
    pub enter_direction: Vec3,
}

/// Something that can be done at a loophole, and the animations for it by what they show.
pub type Act = (Name, Vec<(Name, Vec<Name>)>);

/// `smart_cover::loophole`. C++ reads the fields up to the acts itself.
#[repr(C)]
pub struct Loophole {
    pub name: Name,
    /// In the space of the cover, like the directions: `fov_position`
    pub place: Vec3,
    pub direction: Vec3,
    pub danger_direction: Vec3,
    pub enter_direction: Vec3,
    pub view: f32,
    pub danger_view: f32,
    pub range: f32,
    /// One can do something there.
    pub is_usable: bool,
    /// One can come in and go out by it.
    pub can_enter: bool,
    pub can_leave: bool,
    /// What one can do there, and for that the animations by what they show.
    pub(super) acts: Vec<Act>,
    /// The animations between two of these.
    changes: Ways<Vec<Name>>,
}

impl Loophole {
    fn sight(&self, looks_for_danger: bool) -> steering::Loophole {
        let (direction, field_of_view) =
            if looks_for_danger { (self.danger_direction, self.danger_view) } else { (self.direction, self.view) };
        steering::Loophole { place: self.place, direction, field_of_view, range: self.range, usable: self.is_usable.into() }
    }

    fn act(&self, act: Name) -> Option<&[(Name, Vec<Name>)]> {
        self.acts.iter().find(|(name, _)| *name == act).map(|(_, shows)| shows.as_slice())
    }

    /// Can one do this there?
    pub fn has(&self, act: Name) -> bool {
        self.act(act).is_some()
    }

    /// `action_animations`: any of those for this.
    pub fn animation(&self, act: Name, shows: Name, random: &mut Random) -> Option<&Name> {
        let (_, list) = self.act(act)?.iter().find(|(name, _)| *name == shows)?;
        any(list, random)
    }

    /// `transition_animations`: any of those between two actions.
    pub fn change(&self, from: Name, to: Name, random: &mut Random) -> Option<&Name> {
        any(&self.changes.find(Stop::from(from), Stop::to(to))?.with, random)
    }
}

/// A direction from a script, which is straight ahead if it is too short. Returns whether it was fine.
fn set_direction(way: &mut Vec3) -> bool {
    // Numbers that are none count as fine
    let is_short = way.square_magnitude() < EPS_L;
    *way = if is_short { Vec3::new(0.0, 0.0, 1.0) } else { way.normalize() };
    !is_short
}

fn any<'l, T>(list: &'l [T], random: &mut Random) -> Option<&'l T> {
    list.get(rules::choose_any(list.len() as u32, random) as usize)
}

/// `transitions::animation_action`: one animation between two loopholes, and where and how it begins.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Step {
    /// In the space of the cover.
    pub place: Vec3,
    /// Empty if he just walks.
    pub animation: Name,
    pub body: u32,
    pub movement: u32,
    pub is_animated: u32,
}

/// `transitions::action`: one of the ways to get from one loophole to the next.
pub struct Passage {
    /// A function of scripts says whether it can be used, and what it is told.
    pub condition: Name,
    pub about: Name,
    pub steps: Vec<Step>,
}

impl Passage {
    /// `animation`: the first one that ends as wanted, or any.
    pub fn step(&self, body: Option<u32>, random: &mut Random) -> Option<&Step> {
        let wanted = body.and_then(|body| self.steps.iter().find(|step| step.body == body));
        wanted.or_else(|| any(&self.steps, random))
    }
}

/// `smart_cover::description`
pub struct Description {
    name: Name,
    /// They stay where they are, C++ and the ways of stalkers have their addresses.
    pub loopholes: Vec<Box<Loophole>>,
    ways: Ways<Vec<Box<Passage>>>,
}

impl Description {
    pub fn new(name: Name) -> Self {
        Description { name, loopholes: Vec::new(), ways: Ways::default() }
    }

    /// Returns which directions are no good, by bits: where it looks, where danger comes from and how one enters.
    pub fn add_loophole(&mut self, outline: &Outline) -> u32 {
        let Outline { name, place, mut direction, mut danger_direction, mut enter_direction } = *outline;
        let mut wrong = 0;
        for (i, way) in [&mut direction, &mut danger_direction, &mut enter_direction].into_iter().enumerate() {
            wrong |= u32::from(!set_direction(way)) << i;
        }
        self.loopholes.push(Box::new(Loophole {
            name,
            place,
            direction,
            danger_direction,
            enter_direction,
            view: 0.0,
            danger_view: 0.0,
            range: 0.0,
            is_usable: false,
            can_enter: false,
            can_leave: false,
            acts: Vec::new(),
            changes: Ways::default(),
        }));
        wrong
    }

    /// Something that can be done at the last loophole.
    pub fn add_act(&mut self, act: Act) {
        if let Some(loophole) = self.loopholes.last_mut() {
            loophole.acts.push(act);
            loophole.is_usable = true;
        }
    }

    /// Can anything be done at the last loophole?
    pub fn is_usable(&self) -> bool {
        self.loopholes.last().is_some_and(|loophole| loophole.is_usable)
    }

    /// The animations between two acts at the last loophole.
    pub fn add_change(&mut self, from: Name, to: Name, cost: f32, animations: Vec<Name>) {
        if let Some(loophole) = self.loopholes.last_mut() {
            *loophole.changes.add(Stop::from(from), Stop::to(to), cost) = animations;
        }
    }

    /// How far one sees from the last loophole, with angles in degrees.
    pub fn set_sight(&mut self, view: f32, danger_view: f32, range: f32) {
        if let Some(loophole) = self.loopholes.last_mut() {
            (loophole.view, loophole.danger_view, loophole.range) = (deg2rad(view), deg2rad(danger_view), range);
        }
    }

    /// A way between two loopholes, or in or out. Returns the list to which passages are added.
    pub fn add_way(&mut self, from: Name, to: Name, cost: f32) -> &mut Vec<Box<Passage>> {
        self.ways.add(Stop::from(from), Stop::to(to), cost)
    }

    pub fn name(&self) -> Name {
        self.name
    }

    /// `process_loopholes`: by which one can come in and go out.
    pub fn open_doors(&mut self) {
        for loophole in &mut self.loopholes {
            loophole.can_enter = self.ways.find(Stop::Enter, Stop::At(loophole.name)).is_some();
            loophole.can_leave = self.ways.find(Stop::At(loophole.name), Stop::Exit).is_some();
        }
    }

    pub fn loophole(&self, name: Name) -> Option<&Loophole> {
        self.loopholes.iter().find(|loophole| loophole.name == name).map(|loophole| &**loophole)
    }

    pub fn at(&self, stop: Stop) -> Option<&Loophole> {
        if let Stop::At(name) = stop { self.loophole(name) } else { None }
    }

    /// The ways to get from one stop straight to another.
    pub fn passages(&self, from: Stop, to: Stop) -> &[Box<Passage>] {
        self.ways.find(from, to).map_or(&[], |way| &way.with)
    }

    /// What the way straight from one stop to another costs.
    pub fn cost(&self, from: Stop, to: Stop) -> f32 {
        self.ways.find(from, to).map_or(0.0, |way| way.cost)
    }

    /// `loophole_path`: the cheapest way, with both ends, and its cost.
    pub fn route(&self, from: Stop, to: Stop) -> Option<(Vec<Stop>, f32)> {
        let (from, to) = (self.ways.place(from)? as u32, self.ways.place(to)? as u32);
        let mut search = Search::<f32, BinaryHeap<f32>>::default();
        let end = search.find(&mut Trip { ways: &self.ways, from, to, at: from })?;
        let mut path = Vec::new();
        search.path(end, &mut path);
        Some((path.into_iter().map(|id| self.ways.0[id as usize].0).collect(), search.last_cost()))
    }
}

/// `CCoverPoint`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoverPoint {
    pub position: Vec3,
    /// The cell, and whether it is a [`Cover`] in the highest bit.
    pub cell: u32,
}

pub const SMART: u32 = 1 << 31;

/// `smart_cover::cover`: a description at a place in a level. C++ knows it up to what is private here (`smart_cover.h`).
#[repr(C)]
pub struct Cover {
    /// First, so that its address is that of the cover
    pub point: CoverPoint,
    /// For C++: where that of `description` is, which is not where an `Rc` points to
    shown: *const Description,
    /// Of the object of the game
    pub name: Name,
    /// Where it is: `object().XFORM()`. The object stays longer than its cover.
    form: *const Matrix,
    pub traits: Traits,
    pub description: Rc<Description>,
    /// Which loopholes can be used here, by their numbers.
    open: Vec<u32>,
    /// The cells of the level at all loopholes.
    cells: Vec<u32>,
}

/// What a cover is for
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Traits {
    /// How far away an enemy has to be if one is in it, and if one is not
    pub enter_distance: f32,
    pub exit_distance: f32,
    pub can_fire: bool,
    pub is_combat: bool,
    pub spare: [u8; 2],
}

impl Cover {
    /// `cell_at`: the cell of the level at a place. `is_open`: by names, whether a loophole can be used here.
    ///
    /// # Safety
    /// `form` stays longer than the cover.
    pub unsafe fn new(
        description: Rc<Description>,
        name: Name,
        point: CoverPoint,
        form: *const Matrix,
        traits: Traits,
        is_open: impl Fn(Name) -> bool,
        cell_at: impl Fn(Vec3) -> u32,
    ) -> Self {
        let place = form.read_unaligned();
        let cells = description.loopholes.iter().map(|loophole| {
            let at = place.transform_tiny(loophole.place);
            cell_at(Vec3 { y: at.y + 2.0, ..at })
        });
        let cells = cells.collect();
        let open = (0..).zip(&description.loopholes).filter(|(_, loophole)| is_open(loophole.name)).map(|(i, _)| i).collect();
        let shown = Rc::as_ptr(&description);
        Cover { point: CoverPoint { cell: point.cell | SMART, ..point }, shown, description, name, form, traits, open, cells }
    }

    /// The loopholes that can be used here
    pub fn open(&self) -> impl Iterator<Item = &Loophole> {
        self.open.iter().filter_map(|&i| self.description.loopholes.get(i as usize)).map(|loophole| &**loophole)
    }

    pub fn form(&self) -> Matrix {
        // SAFETY: the object is there, as said above
        unsafe { self.form.read_unaligned() }
    }

    /// `best_loophole`: the best to shoot at a target, and how good it is. `min_distance`: the target has to be this far
    /// away. Without it any loophole is fine that looks there.
    pub fn best(&self, target: Vec3, min_distance: Option<f32>) -> (Option<&Loophole>, f32) {
        let list: Vec<&Loophole> = self.open().collect();
        let sights: Vec<steering::Loophole> = list.iter().map(|loophole| loophole.sight(false)).collect();
        let (best, value) = steering::best_loophole(&self.form(), &sights, target, min_distance);
        (best.map(|i| list[i]), value)
    }

    /// The best loophole if he is in this cover or not: the enemy has to be further away then.
    pub fn best_against(&self, target: Vec3, is_inside: bool) -> (Option<&Loophole>, f32) {
        let Traits { enter_distance, exit_distance, .. } = self.traits;
        self.best(target, Some(if is_inside { enter_distance } else { exit_distance }))
    }

    /// `is_position_in_fov`, `is_position_in_danger_fov`
    pub fn sees(&self, loophole: &Loophole, looks_for_danger: bool, target: Vec3) -> bool {
        loophole.sight(looks_for_danger).sees(&self.form(), target)
    }

    /// `is_position_in_range`
    pub fn reaches(&self, loophole: &Loophole, target: Vec3) -> bool {
        // A distance that is not a number is near enough
        let is_too_far = rules::distance(&self.form(), loophole.place, target) > loophole.range;
        !is_too_far
    }

    pub(super) fn cell(&self, loophole: *const Loophole) -> u32 {
        let place = self.description.loopholes.iter().position(|known| core::ptr::eq(&**known, loophole));
        place.and_then(|i| self.cells.get(i).copied()).unwrap_or(u32::MAX)
    }
}

mod ffi {
    //! Declared in `src/xrGame/xr_rs_stalker_covers.h`.
    use super::*;
    use core::ptr::null;

    macro_rules! entries {
        ($($(#[$doc:meta])* fn $name:ident($($arg:ident: $type:ty),*) $(-> $result:ty)? $body:block)*) => {$(
            $(#[$doc])*
            /// # Safety
            /// What is passed is from here and still there, and every other pointer is good for the call.
            #[no_mangle]
            pub unsafe extern "C" fn $name($($arg: $type),*) $(-> $result)? $body
        )*};
    }

    entries! {
        fn xr_rs_smart_cover_best(cover: &Cover, target: *const Vec3, is_inside: bool) -> *const Loophole {
            cover.best_against(target.read_unaligned(), is_inside).0.map_or(null(), |loophole| loophole)
        }
        fn xr_rs_smart_cover_sees(cover: &Cover, loophole: &Loophole, looks_for_danger: bool, target: *const Vec3) -> bool {
            cover.sees(loophole, looks_for_danger, target.read_unaligned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(i: usize) -> Name {
        Name((i * 8) as *const c_void)
    }

    #[test]
    fn takes_the_cheapest_way() {
        let mut it = Description::new(name(9));
        for (from, to, cost) in [(0, 1, 1.0), (1, 2, 5.0), (1, 3, 1.0), (3, 2, 1.0), (2, 0, 1.0)] {
            it.ways.add(Stop::from(name(from)), Stop::to(name(to)), cost);
        }
        let at = |i| Stop::At(name(i));
        assert_eq!(it.route(Stop::Enter, Stop::Exit), Some((vec![Stop::Enter, at(1), at(3), at(2), Stop::Exit], 4.0)));
        assert_eq!(it.route(at(2), at(2)), Some((vec![at(2)], 0.0)));
        assert_eq!(it.route(at(2), at(1)), None);
    }
}

/// Only for the rig `oracle/level_covers`: everything that a description says.
#[cfg(not(windows))]
mod tell {
    use super::*;

    /// # Safety
    /// The description is there.
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_smart_tell(of: &Description, say: unsafe extern "C" fn(what: u32, name: Name, number: f32)) {
        let stop = |stop: Stop| match stop {
            Stop::At(name) => say(1, name, 0.0),
            Stop::Enter => say(2, Name::NONE, 0.0),
            Stop::Exit => say(3, Name::NONE, 0.0),
        };
        say(0, of.name, 0.0);
        for l in &of.loopholes {
            say(10, l.name, 0.0);
            for v in [l.place, l.direction, l.danger_direction, l.enter_direction] {
                [v.x, v.y, v.z].into_iter().for_each(|x| say(11, Name::NONE, x));
            }
            [l.view, l.danger_view, l.range].into_iter().for_each(|x| say(12, Name::NONE, x));
            say(13, Name::NONE, [l.is_usable, l.can_enter, l.can_leave].into_iter().fold(0.0, |all, it| all * 2.0 + f32::from(u8::from(it))));
            for (act, shows) in &l.acts {
                say(14, *act, 0.0);
                for (show, list) in shows {
                    say(15, *show, 0.0);
                    list.iter().for_each(|name| say(16, *name, 0.0));
                }
            }
            for (from, ways) in &l.changes.0 {
                stop(*from);
                for way in ways {
                    say(17, Name::NONE, way.to as f32);
                    say(18, Name::NONE, way.cost);
                    way.with.iter().for_each(|name| say(19, *name, 0.0));
                }
            }
        }
        for (from, ways) in &of.ways.0 {
            stop(*from);
            for way in ways {
                say(20, Name::NONE, way.to as f32);
                say(21, Name::NONE, way.cost);
                for passage in &way.with {
                    say(22, passage.condition, 0.0);
                    say(23, passage.about, 0.0);
                    for s in &passage.steps {
                        [s.place.x, s.place.y, s.place.z].into_iter().for_each(|x| say(24, Name::NONE, x));
                        say(25, s.animation, s.body as f32);
                        say(26, Name::NONE, s.movement as f32);
                        say(27, Name::NONE, s.is_animated as f32);
                    }
                }
            }
        }
    }
}
