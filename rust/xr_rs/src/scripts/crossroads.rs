//! The places of all levels and the ways between them as scripts see them: `game_graph()`. Was in `src/xrGame/game_graph_script.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::bind::offer::{free, known, offer_to_all, only_read, overload, Answer, Constant, New, Nothing, Pointer, Text, There, With};
use super::bind::whole::Whole;
use super::lua::{lua, State, GLOBALS};
use crate::math::Vec3;
use crate::navigation::game_graph::{GameGraph, Vertex};
use crate::navigation::here;
use crate::navigation::whole_map::Map as Graph;
use core::ffi::c_int;

/// `GameGraph::LEVEL_MAP::value_type`: one of `levels()`
#[derive(Clone, Copy)]
pub struct Level {
    id: u8,
}
known!(Graph = "CGameGraph@", Level = "SLevel@GameGraph@", Vertex = "CVertex@GameGraph@");

type G = *const Graph;
type V = *const Vertex;

unsafe fn game<'a>(g: G) -> GameGraph<'a> {
    (*g).graph()
}

fn map<'a>() -> &'a Graph {
    here::map().expect("there are no places of all levels without a game")
}

/// The graph of the engine
pub(super) unsafe fn whole<'a>() -> GameGraph<'a> {
    map().graph()
}

/// The levels of a graph for the `for` of a script (`return_stl_iterator`)
struct Levels {
    all: [u8; 256],
    count: u32,
    at: u32,
}

unsafe extern "C-unwind" fn next_level(l: *mut State) -> c_int {
    let levels = &mut *(lua().touserdata)(l, GLOBALS - 1).cast::<Levels>();
    if levels.at >= levels.count {
        (lua().pushnil)(l);
        return 1;
    }
    let id = levels.all[levels.at as usize];
    levels.at += 1;
    New(Level { id }).give(l)
}

impl Answer for Levels {
    unsafe fn give(self, l: *mut State) -> c_int {
        (lua().newuserdata)(l, size_of::<Self>()).cast::<Self>().write(self);
        (lua().pushcclosure)(l, next_level, 1);
        1
    }
}

/// `{[level_id] = true}` of all levels to which a way of this one goes
unsafe fn neighbours(l: *mut State, graph: GameGraph, level: u32) -> c_int {
    (lua().createtable)(l, 0, 0);
    for vertex in graph.vertices().iter().filter(|v| u32::from(v.level_id()) == level) {
        for edge in graph.edges(vertex) {
            let other = graph.vertex(edge.vertex_id.into()).level_id();
            if u32::from(other) != level {
                (lua().pushboolean)(l, 1);
                (lua().rawseti)(l, -2, other.into());
            }
        }
    }
    1
}

/// What was put on the stack is the answer.
struct Many(c_int);
impl Answer for Many {
    unsafe fn give(self, _: *mut State) -> c_int {
        self.0
    }
}

/// # Safety
/// `l` is a state of Lua.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_crossroads(l: *mut State) {
    Whole::<Level>::new(c"GameGraph__LEVEL_MAP__value_type")
        .fields(vec![
            only_read(c"id", |level: *mut Level| f64::from((*level).id)),
            // The class of this was one that nobody had offered, so it ended the game.
            only_read(c"level", |_: *mut Level| Err::<Nothing, _>("scripts have no class for a level, ask alife():level_name(id)")),
        ])
        .register(l, None);
    offer_to_all(l, &[(c"game_graph", free(|| Constant::<Graph>(map())))]);
    Whole::<Graph>::new(c"CGameGraph")
        .functions(vec![
            (c"accessible", vec![
                overload(|g: G, vertex: u32| game(g).accessible(vertex)),
                overload(|g: G, vertex: u32, to: bool| {
                    (*g).game().set_open(vertex, to);
                    Nothing
                }),
            ]),
            (c"valid_vertex_id", vec![overload(|g: G, vertex: u32| (vertex as usize) < game(g).vertices().len())]),
            (c"vertex", vec![overload(|g: G, vertex: u32| Constant::<Vertex>(game(g).vertex(vertex)))]),
            (c"vertex_id", vec![overload(|g: G, vertex: There<Pointer<Vertex>>| {
                let first = game(g).vertices().as_ptr() as usize;
                f64::from(((vertex.0 .0 as usize).wrapping_sub(first) / size_of::<Vertex>()) as u16)
            })]),
            (c"levels", vec![overload(|g: G| {
                let mut levels = Levels { all: [0; 256], count: 0, at: 0 };
                for (to, level) in levels.all.iter_mut().zip((*g).levels()) {
                    *to = level.id;
                    levels.count += 1;
                }
                levels
            })]),
            (c"level_neighbours", vec![overload(|g: G, level: u32| With(move |l| Many(neighbours(l, game(g), level))))]),
            // Nil if the graph has no such level
            (c"nearest_vertex", vec![overload(|g: G, level: There<Text>, point: Vec3| {
                (*g).level(level.0.bytes()).and_then(|level| game(g).nearest(level.id, point)).map(|(vertex, _)| f64::from(vertex))
            })]),
        ])
        .register(l, None);
    Whole::<Vertex>::new(c"GameGraph__CVertex")
        .functions(vec![
            (c"level_point", vec![overload(|v: V| New::<Vec3>((*v).level_point))]),
            (c"game_point", vec![overload(|v: V| New::<Vec3>((*v).game_point))]),
            (c"level_id", vec![overload(|v: V| f64::from((*v).level_id()))]),
            (c"level_vertex_id", vec![overload(|v: V| f64::from((*v).level_vertex_id()))]),
        ])
        .register(l, None);
}
