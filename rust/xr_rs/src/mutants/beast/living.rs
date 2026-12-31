//! Where a mutant lives and with whom: what its [`Home`](super::Home) and the squads ask

use super::super::home::{Ask as HomeAsk, Host as HomeHost, Point, Settings, Where};
use super::super::squad::Scatter;
use super::super::squads::{Goal, Head, Host as SquadHost, Somebody, Squad, Squads, NO_GOAL};
use super::super::body;
use super::*;
use crate::math::random::random_dir;
use crate::navigation::paths_ffi::find_mended;
use crate::weather_config::Section;

// ---- home

unsafe extern "C-unwind" fn ask(ctx: *mut c_void, what: HomeAsk, a: u32, b: u32) -> u32 {
    let game = game();
    match what {
        HomeAsk::Roll => game.random().rand_i_range(0, a as i32) as u32,
        HomeAsk::RollBetween => game.random().rand_f_range(f32::from_bits(a), f32::from_bits(b)).to_bits(),
        HomeAsk::IsValid => level(|graph| graph.valid(a)).into(),
        HomeAsk::IsAccessible => Beast::of(ctx).zones().allow_cell(a).into(),
    }
}

unsafe extern "C-unwind" fn node_around(ctx: *mut c_void, node: u32, from: f32, to: f32, tries: u32) -> u32 {
    Beast::of(ctx).cell_around(node, from, to, tries).0
}

unsafe extern "C-unwind" fn cover_around(ctx: *mut c_void, place: &Vec3, from: f32, to: f32) -> u32 {
    Beast::of(ctx).best_cover(*place, *place, from, to).map_or(NONE, |spot| spot.cell)
}

unsafe extern "C-unwind" fn node_at(_: *mut c_void, place: &Vec3, node: &mut u32) -> u32 {
    let found = level(|graph| graph.valid_position(*place).then(|| graph.vertex_id(*place)));
    if let Some(found) = found {
        *node = found;
    }
    found.is_some().into()
}

unsafe extern "C-unwind" fn place_of(_: *mut c_void, node: u32, place: &mut Vec3) {
    *place = level(|graph| graph.position(node));
}

fn point_of(node: u32, place: Vec3) -> Point {
    level(|graph| {
        let is_valid = graph.valid(node);
        Point { node, is_valid: is_valid.into(), node_place: if is_valid { graph.position(node) } else { Vec3::ZERO }, place }
    })
}

unsafe fn path_of(name: *const c_char) -> Option<Vec<Point>> {
    let way = if name.is_null() { null() } else { find_mended(text(name).to_bytes(), true) };
    way.as_ref().map(|way| way.points().iter().map(|point| point_of(point.cell, point.position)).collect())
}

/// A script says how far it may go: at least, at most, and in between.
fn told(&[least, most, middle]: &[f32; 3], is_aggressive: bool) -> Settings {
    Settings { least, middle, most, has_middle: 1, least_move: 0, most_move: 0, is_aggressive: is_aggressive.into() }
}

impl Beast {
    /// The best cover against `place` for somebody who is at `from`
    pub(super) unsafe fn best_cover(&self, from: Vec3, place: Vec3, least: f32, most: f32) -> Option<Spot> {
        self.cover(&CoverWish { from, place, least, most, deviation: 0.0, radius: 30.0, is_close: false })
    }

    pub(super) unsafe fn lives_at(&self, to: Where, dir: Vec3) -> u32 {
        let host = HomeHost { ctx: self.ctx(), ask, node_around, cover_around, node_at, place_of, place: self.place(), dir: self.object.direction(), node: self.cell() };
        self.home.choose(to, dir, &host)
    }

    /// From what the level says of the mutant
    pub(super) unsafe fn finds_home(&self) {
        const HOME: &CStr = c"home";
        let mut settings = Settings { least: 20.0, middle: 0.0, most: 40.0, has_middle: 0, least_move: 7, most_move: 10, is_aggressive: 0 };
        let ini = (*self.object.life()).ini;
        let mut path = None;
        if !ini.is_null() && has_section_in(ini, HOME) {
            let config = config_of(ini);
            let home = Section::new(&config, HOME);
            path = home.ask_text(c"path", true).and_then(|name| path_of(name.as_ptr()));
            let number = |key: &CStr, to: &mut u32| {
                if let Some(text) = home.ask_text(key, false) {
                    *to = crate::num::atoi(text.to_bytes()) as u32;
                }
            };
            settings.least = home.float_if(c"radius_min").unwrap_or(settings.least);
            settings.most = home.float_if(c"radius_max").unwrap_or(settings.most);
            if let Some(middle) = home.float_if(c"radius_middle") {
                (settings.middle, settings.has_middle) = (middle, 1);
            }
            number(c"min_move_dist", &mut settings.least_move);
            number(c"max_move_dist", &mut settings.most_move);
        }
        self.home.load(&settings, path);
    }
}

// ---- squads

static SQUADS: AtomicPtr<Squads> = AtomicPtr::new(null_mut());

unsafe fn squads() -> &'static Squads {
    let mut squads = SQUADS.load(Ordering::Relaxed);
    if squads.is_null() {
        squads = Box::into_raw(Box::default());
        SQUADS.store(squads, Ordering::Relaxed);
    }
    &*squads
}

unsafe extern "C-unwind" fn look(_: *mut c_void, who: Who, to: &mut Somebody) {
    let object = object(who);
    let is_alive = game().life_of(who).is_some_and(|life| life.is_alive());
    *to = Somebody { place: object.position(), is_alive: is_alive.into(), is_gone: object.goes().into() };
}

unsafe extern "C-unwind" fn look_at_leader(_: *mut c_void, who: Who, leader: &mut Head) {
    let object = object(who);
    let form = object.place();
    leader.at.place = form.c;
    leader.at.dir = form.k;
    leader.at.right = form.i;
    leader.node = cell_of(object);
}

unsafe extern "C-unwind" fn scatter(_: *mut c_void, all: *mut Scatter, count: u32) {
    let random = game().random();
    for i in 0..count as usize {
        let dir = random_dir(random);
        all.add(i).write(Scatter { dir, distance: random.rand_f_range(10.0, 15.0) });
    }
}

unsafe extern "C-unwind" fn set_number(_: *mut c_void, who: Who, number: u32) {
    if let Some(life) = game().life_of(who) {
        (*life.being).squad_index = number as u8;
    }
}

unsafe extern "C-unwind" fn set_enemy(_: *mut c_void, who: Who, enemy: Who) {
    if let Some(beast) = game().beast(who).as_ref() {
        beast.knows.shown.script_enemy.set(enemy);
    }
}

/// The game, for a squad
pub(in crate::mutants) static WORLD: SquadHost = SquadHost { ctx: null_mut(), look, look_at_leader, scatter, set_number, set_enemy };

/// Team, squad and group of somebody
unsafe fn place_in(who: Who) -> Option<[u8; 3]> {
    game().life_of(who).map(|life| [(*life.being).team as u8, (*life.being).squad as u8, (*life.being).group as u8])
}

/// The squad of somebody. None if nobody has been in it
pub(in crate::mutants) unsafe fn squad_of(who: Who) -> Option<&'static Squad> {
    let place = place_in(who)?;
    let squad: *const Squad = squads().0.borrow().get(&place).map_or(null(), |squad| &raw const **squad);
    // They stay where they are until the end.
    squad.as_ref()
}

/// Into the squad of those with the same team, squad and group
pub(in crate::mutants) unsafe fn joins(who: Who) {
    if let Some(place) = place_in(who) {
        squads().0.borrow_mut().entry(place).or_insert_with(|| Box::new(Squad::new())).join(who);
    }
}

pub(in crate::mutants) unsafe fn leaves(who: Who) {
    if let Some(squad) = squad_of(who) {
        squad.leave(who);
    }
}

/// Somebody is gone.
pub(super) unsafe fn forget(who: Who) {
    squads().0.borrow().values().for_each(|squad| squad.forget(who));
}

impl Beast {
    pub(super) unsafe fn squad(&self) -> Option<&'static Squad> {
        squad_of(self.me())
    }

    /// `squad_notify`: tells its squad what it is up to.
    pub(super) unsafe fn tells_squad(&self, state: u32) {
        const OF_ENEMY: u32 = 1;
        const OF_LEADER: u32 = 2;
        let what = body::goal_of(state);
        let Some(squad) = self.squad() else { return };
        let who = match what >> 8 {
            OF_ENEMY => self.knows.shown.enemy.get(),
            OF_LEADER => squad.leader(),
            _ => null(),
        };
        squad.is_up_to(self.me(), Goal { kind: what & 0xff, who, ..NO_GOAL });
    }
}

/// For scripts. Radii: least, most, middle
impl Beast {
    pub(super) unsafe fn has_home_on(&self, path: *const c_char, radii: &[f32; 3], is_aggressive: bool) {
        self.home.settle(&told(radii, is_aggressive), path_of(path), None)
    }

    pub(super) unsafe fn has_home_at(&self, cell: u32, radii: &[f32; 3], is_aggressive: bool) {
        self.home.settle(&told(radii, is_aggressive), None, Some(point_of(cell, Vec3::ZERO)))
    }
}

exports! {
    // ---- the squads of mutants and rats

    /// The game ends.
    fn xr_rs_pack_end() {
        let squads = SQUADS.swap(null_mut(), Ordering::Relaxed);
        if !squads.is_null() {
            drop(Box::from_raw(squads));
        }
    }
}
