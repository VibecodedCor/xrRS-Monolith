//! What marks and maps ask the game.

use crate::navigation::here;
use super::player_menu::slot;
use super::things;
use crate::things::viewer;
use crate::alife::game;
use crate::entities::cast::stands;
use crate::entities::fields::{ALifeCreatureAbstractFields, ALifeObjectFields, Entity};
use crate::entities::kinds::Kind;
use crate::items::small::Dressed;
use crate::entities::terrain;
use crate::engine_core::configs::config_of;
use crate::npc_memory::mind::World;
use crate::object::{Kind as Part, Object};
use crate::scripts::owners::Carrier;
use crate::{creatures, the_level, whole};
use crate::configs::{self, Config};
use crate::file_system::game::files;
use crate::rules::relations::Person;
use crate::math::{Rect, Vec3};
use core::ffi::{c_void, CStr};

/// What the server knows of an object. It is there as long as the marks of the object
pub type OnServer = Option<Entity<'static>>;
/// `CMapLocation`, for C++
pub type MarkFace = *const c_void;

/// What the server knows of it
#[derive(Clone, Copy, Default)]
pub struct ServerState {
    /// On the graph of levels
    pub vertex: u16,
    /// It is an object of the level now.
    pub online: bool,
    pub shows_on_maps: bool,
}

/// Where something is, and where it looks
#[derive(Clone, Copy)]
pub struct Body {
    pub at: Vec3,
    pub way: Vec3,
    pub object: u16,
}

/// How somebody stands to the player
pub struct Relation {
    pub who: Person,
    pub player: Person,
    /// By the server
    pub alive: bool,
}

/// What is known of an object, and of the player
#[derive(Clone, Copy, Default)]
pub struct Sight {
    /// How far away, and how much higher
    pub distance: f32,
    pub above: f32,
    /// How far a helmet shows enemies, or 0
    pub helmet: f32,
    pub dead: bool,
    pub visible: bool,
}

// ---- the level and the player ----

/// The name of the level that is played, or an empty one
pub fn level<'a>() -> &'a CStr {
    let name = the_level::name();
    // SAFETY: names stay as long as the game
    if name.is_null() { c"" } else { unsafe { CStr::from_ptr(name) } }
}
/// The vertex of the graph where the player is
pub unsafe fn player_vertex() -> u16 {
    creatures::player().map_or(u16::MAX, |player| (*player.stands_on()).point)
}

// ---- the map of all levels ----

/// The name of the level where a vertex is, or an empty one. None without a map
pub fn level_of(vertex: u16) -> Option<&'static CStr> {
    let map = here::map()?;
    Some(map.level_of(vertex.into()).and_then(|id| map.level_of_id(id)).map_or(c"", |level| &*level.name))
}
pub fn vertex_place(vertex: u16) -> Vec3 {
    here::map().map_or(Vec3::ZERO, |map| map.graph().vertex(vertex.into()).level_point)
}
/// The way as the player walks: all vertices, the first of them last. Empty if there is none
pub unsafe fn way(from: u16, to: u16) -> Vec<u16> {
    let terrains = creatures::player().map_or(Vec::new(), |player| {
        let own = (*player.life()).ini;
        terrain::of(player.section().text(), (!own.is_null()).then(|| &*config_of(own.cast())))
    });
    here::way_over_map(from.into(), to.into(), &terrains, |way| way.iter().map(|&v| v as u16).collect()).unwrap_or_default()
}

// ---- the server and the objects of the level ----

pub unsafe fn on_server(object: u16) -> OnServer {
    game::life().as_ref()?.entity(object)
}
pub unsafe fn server_state(entity: Entity) -> ServerState {
    const VISIBLE_FOR_MAP: u32 = 1 << 10;
    let of = entity.of::<ALifeObjectFields>();
    ServerState { vertex: of.graph_id, online: of.online, shows_on_maps: of.flags & VISIBLE_FOR_MAP != 0 }
}

fn body(object: Object) -> Body {
    Body { at: object.position(), way: object.direction(), object: object.id() }
}
/// None if it is no object of this level now
pub unsafe fn object(id: u16) -> Option<Body> {
    whole::game().find_any(id).map(body)
}
/// The one who is played
pub unsafe fn entity() -> Option<Body> {
    crate::things::owner().map(body)
}
/// The one through whose eyes the game is seen
pub unsafe fn eyes() -> Option<Body> {
    viewer().map(body)
}

// ---- people ----

/// None if one of the two is gone
pub unsafe fn relation(who: Entity, player: u16) -> Option<Relation> {
    let player = on_server(player)?;
    if !who.is(Kind::ALifeTraderAbstract) || !player.is(Kind::ALifeTraderAbstract) {
        return None;
    }
    let alive = !who.is(Kind::ALifeCreatureAbstract) || who.of::<ALifeCreatureAbstractFields>().health > 0.0; // or a trader
    Some(Relation { who: stands(who), player: stands(player), alive })
}
/// None if it is no object of this level now. `looks`: whether it matters if the player sees it
pub unsafe fn sight(id: u16, player: u16, looks: bool) -> Option<Sight> {
    let object = whole::game().find_any(id).filter(|it| it.is(Part::GameObject))?;
    let player = whole::game().find_any(player)?;
    let dead = object.is(Part::EntityAlive) && creatures::health(object) <= 0.0;
    let (at, from) = (object.position(), player.position());
    let mut sight = Sight { distance: from.distance_to(at), above: at.y - from.y, helmet: 0.0, dead, visible: false };
    if looks && !dead {
        let helmet = Carrier::of(player).and_then(|who| things::worn_in(who.bag(), slot::HELMET, Part::Helmet)).and_then(|it| Dressed::of(it));
        sight.helmet = helmet.map_or(0.0, |it| it.own.enemies);
        sight.visible = sees(player, object);
    }
    Some(sight)
}

unsafe fn sees(player: Object, object: Object) -> bool {
    let mind = super::game_host::mind(player);
    mind.sees(object.address() as usize, false, World::of(mind))
}

/// `game.ltx`
pub fn game_ini() -> &'static Config {
    crate::engine_core::configs::of_game()
}
/// The settings of a level that is not played now
pub fn ini_of(level: &CStr) -> Config {
    Config::of_file(&files().path_in(c"$game_levels$", &[level.to_bytes(), b"\\level.ltx"].concat()))
}
/// Those of the level that is played, if there is one
pub fn ini_here<'a>() -> Option<&'a Config> {
    the_level::config()
}

/// Settings, and a section of them
#[derive(Clone, Copy)]
pub struct Section<'a>(pub &'a Config, pub &'a CStr);

impl<'a> Section<'a> {
    pub fn is_there(self) -> bool {
        self.0.section(self.1.to_bytes()).is_some()
    }
    pub fn has(self, line: &CStr) -> bool {
        // SAFETY: these only look
        unsafe { configs::xr_rs_config_has(self.0, self.1.as_ptr(), line.as_ptr()) != 0 }
    }
    /// This and the next three stop the game if there is no such line.
    pub fn text(self, line: &CStr) -> &'a CStr {
        unsafe { super::page::said(configs::xr_rs_config_needed(self.0, self.1.as_ptr(), line.as_ptr())) }
    }
    pub fn number(self, line: &CStr) -> f32 {
        unsafe { configs::xr_rs_config_float(self.0, self.1.as_ptr(), line.as_ptr()) }
    }
    pub fn rect(self, line: &CStr) -> Rect {
        let mut to = [0.0; 4];
        unsafe { configs::xr_rs_config_floats(self.0, self.1.as_ptr(), line.as_ptr(), to.as_mut_ptr(), 4) };
        Rect::new(to[0], to[1], to[2], to[3])
    }
    pub fn color(self, line: &CStr) -> u32 {
        unsafe { configs::xr_rs_config_color(self.0, self.1.as_ptr(), line.as_ptr()) }
    }
    pub fn number_if_there(self, line: &CStr) -> Option<f32> {
        self.has(line).then(|| self.number(line))
    }
}
