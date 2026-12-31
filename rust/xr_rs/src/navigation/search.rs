//! `CAStar`, `CDijkstra` and their data storages, ported from `src/xrGame`: `a_star_inline.h`,
//! `dijkstra_inline.h`, `data_storage_bucket_list_inline.h`, `data_storage_binary_heap_inline.h`,
//! `vertex_manager_fixed_inline.h`, `vertex_allocator_fixed_inline.h`, `vertex_path_inline.h` and
//! `edge_path_inline.h`.
//!
//! In C++ these are templates put together from parts that point at each other's vertices. Here
//! the vertices of a search sit in one `Vec` and refer to each other by number.
//!
//! The storage lives as long as the game: nothing is cleared between searches. Each search gets a
//! new number, and whatever carries an older one counts as absent.

/// "No vertex": the null pointer of the C++ code.
const NIL: u32 = u32::MAX;

/// `_dist_type`: what the way so far, the estimate and their sum are counted in.
pub trait Cost: Copy + PartialOrd + Default {
    fn plus(self, other: Self) -> Self;
}
impl Cost for f32 {
    fn plus(self, other: f32) -> f32 {
        self + other
    }
}
impl Cost for u16 {
    fn plus(self, other: u16) -> u16 {
        self.wrapping_add(other)
    }
}

/// One vertex the search has seen. Its sum of `g` and `h`, `f`, is kept by the open list.
#[derive(Clone, Copy)]
struct Node<C> {
    /// Cost of the way from the start.
    g: C,
    /// Estimate of the way to the goal.
    h: C,
    /// Number of the vertex in its graph.
    id: u32,
    back: u32,
    /// Which neighbour of `back` it is.
    edge: u32,
}

/// A graph and a question about it: the `CPathManager` templates.
pub trait Problem<C: Cost> {
    /// `init`: called once at the start of the search. Returns the start vertex.
    fn start(&mut self) -> u32;
    /// Guess of the cost from `id` to the goal.
    fn estimate(&self, id: u32) -> C;
    /// Is `id`, the best open vertex, the goal? If not, its neighbours are asked for next.
    fn is_goal(&mut self, id: u32) -> bool;
    /// Should the search give up? `best` is the lowest `f` that is open.
    fn is_limit_reached(&self, iteration: u32, visited: u32, best: C) -> bool;
    /// How many neighbours the vertex last given to `is_goal` has.
    fn neighbours(&self) -> u32;
    /// Neighbour `i` of that vertex; None if it may not be entered.
    fn neighbour(&mut self, i: u32) -> Option<u32>;
    /// May this neighbour be entered? Only asked about one that the search has not seen yet, which
    /// saves the question for most of them.
    fn may_enter(&self, _id: u32) -> bool {
        true
    }
    /// Cost of going to neighbour `i`, the last one `neighbour` gave out.
    fn cost(&self, i: u32) -> C;
}

/// The open list: which vertex is looked at next. It knows vertices by the order in which the
/// search met them and is told their `f`.
pub trait OpenList<C: Cost> {
    fn begin(&mut self);
    /// Takes the vertex with the lowest `f` out of the list.
    fn take_best(&mut self) -> Option<(u32, C)>;
    fn add(&mut self, slot: u32, f: C);
    /// `f` of an open vertex went down.
    fn decrease(&mut self, slot: u32, f: C);
}

/// Gives the vertices in the order of `CDataStorageBucketList`: the lowest `f` first, and among
/// equals the one added or lowered last.
///
/// C++ sorts the vertices into 8192 lists by ranges of `f` and walks along a list to put one in its
/// place, on a large level past a hundred others each time. That order leaves nothing open, so any
/// queue that follows it gives the same way. Here vertices with the same `f`, of which a level has
/// many, are stacked in a run, and a heap says which run is the best. The one difference is a NaN,
/// which only a broken graph can bring in: it comes last here, but early in C++.
pub struct NewestFirst {
    /// The `key` of each run, the largest on top.
    heap: std::collections::BinaryHeap<u64>,
    runs: Vec<Run>,
    /// The run made last for some values of `f`, by `recent_place`. A value that lost its place gets a new
    /// run, which goes before its older ones.
    recent: [u32; RECENT],
    entries: Vec<Entry>,
    /// The last entry of each vertex. Its earlier ones, from before it was lowered, are void.
    latest: Vec<u32>,
}

struct Run {
    /// NaN once the run has left the heap.
    f: f32,
    /// The entry on top or NIL
    top: u32,
}

/// Made each time a vertex is added or lowered.
struct Entry {
    slot: u32,
    /// The entry below it in its run or NIL
    below: u32,
}

const RECENT: usize = 256;

impl Default for NewestFirst {
    fn default() -> Self {
        NewestFirst { heap: Default::default(), runs: Vec::new(), recent: [0; RECENT], entries: Vec::new(), latest: Vec::new() }
    }
}

impl NewestFirst {
    fn recent_place(f: f32) -> usize {
        (f.to_bits().wrapping_mul(0x9E37_79B1) >> 24) as usize
    }

    /// Grows as `f` goes down and, for the same `f`, with the number of the run.
    fn key(f: f32, run: u32) -> u64 {
        let bits = f.to_bits();
        let ascending = if bits >> 31 == 0 { bits | 1 << 31 } else { !bits };
        (!ascending as u64) << 32 | run as u64
    }

    /// Makes an entry for the vertex and returns its number.
    fn put(&mut self, slot: u32, f: f32) -> u32 {
        let f = f + 0.0; // makes a 0 of -0
        let entry = self.entries.len() as u32;
        let place = Self::recent_place(f);
        // What an earlier search left there does no harm: had this one made a run for `f`, it would
        // have put that here
        match self.runs.get_mut(self.recent[place] as usize) {
            Some(run) if run.f == f => {
                self.entries.push(Entry { slot, below: run.top });
                run.top = entry;
            }
            _ => {
                let run = self.runs.len() as u32;
                self.entries.push(Entry { slot, below: NIL });
                self.runs.push(Run { f, top: entry });
                self.recent[place] = run;
                self.heap.push(Self::key(f, run));
            }
        }
        entry
    }
}

impl OpenList<f32> for NewestFirst {
    fn begin(&mut self) {
        self.heap.clear();
        self.runs.clear();
        self.entries.clear();
        self.latest.clear();
    }

    #[inline]
    fn take_best(&mut self) -> Option<(u32, f32)> {
        while let Some(&key) = self.heap.peek() {
            let run = &mut self.runs[key as u32 as usize];
            while run.top != NIL {
                let entry = run.top;
                let Entry { slot, below } = self.entries[entry as usize];
                run.top = below;
                if self.latest[slot as usize] == entry {
                    return Some((slot, run.f));
                }
            }
            run.f = f32::NAN;
            self.heap.pop();
        }
        None
    }

    fn add(&mut self, slot: u32, f: f32) {
        let entry = self.put(slot, f);
        self.latest.push(entry);
    }

    fn decrease(&mut self, slot: u32, f: f32) {
        self.latest[slot as usize] = self.put(slot, f);
    }
}

/// `CDataStorageBinaryHeap`: `std::push_heap` and `std::pop_heap` as in Microsoft's library, which
/// decide the order of equals.
pub struct BinaryHeap<C> {
    /// `f` and the vertex
    heap: Vec<(C, u32)>,
}

impl<C> Default for BinaryHeap<C> {
    fn default() -> Self {
        BinaryHeap { heap: Vec::new() }
    }
}

impl<C: Cost> BinaryHeap<C> {
    /// Moves the vertex at `at` up to its place.
    fn rise(&mut self, mut at: usize) {
        let vertex = self.heap[at];
        while at > 0 {
            let parent = (at - 1) / 2;
            if !(self.heap[parent].0 > vertex.0) {
                break;
            }
            self.heap[at] = self.heap[parent];
            at = parent;
        }
        self.heap[at] = vertex;
    }
}

impl<C: Cost> OpenList<C> for BinaryHeap<C> {
    fn begin(&mut self) {
        self.heap.clear();
    }

    fn take_best(&mut self) -> Option<(u32, C)> {
        let last = self.heap.pop()?;
        let Some(&(f, slot)) = self.heap.first() else { return Some((last.1, last.0)) };
        let len = self.heap.len();
        // The hole at the top sinks to the bottom along the better children, then `last` rises
        let mut hole = 0;
        while hole < (len - 1) / 2 {
            let mut child = 2 * hole + 2;
            if self.heap[child].0 > self.heap[child - 1].0 {
                child -= 1;
            }
            self.heap[hole] = self.heap[child];
            hole = child;
        }
        if hole == (len - 1) / 2 && len % 2 == 0 {
            self.heap[hole] = self.heap[len - 1];
            hole = len - 1;
        }
        self.heap[hole] = last;
        self.rise(hole);
        Some((slot, f))
    }

    fn add(&mut self, slot: u32, f: C) {
        match self.heap.first().copied() {
            // One that is as good as the best takes its place at once
            Some(best) if !(best.0 < f) => {
                self.heap.push(best);
                self.heap[0] = (f, slot);
            }
            _ => self.heap.push((f, slot)),
        }
        self.rise(self.heap.len() - 1);
    }

    fn decrease(&mut self, slot: u32, f: C) {
        if let Some(at) = self.heap.iter().position(|v| v.1 == slot) {
            self.heap[at].0 = f;
            self.rise(at);
        }
    }
}

/// `CAStar` with `CVertexManagerFixed`, `CVertexAllocatorFixed` and `CVertexPath`.
pub struct Search<C: Cost, Q: OpenList<C>> {
    open: Q,
    /// The vertices of this search in the order it met them.
    nodes: Vec<Node<C>>,
    /// For each vertex of the graph, the search that last saw it and where in `nodes` it is, or NIL
    /// once the search is done with it.
    index: Vec<(u32, u32)>,
    search: u32,
    /// Where the vertex looked at last is.
    last: u32,
}

impl<C: Cost, Q: OpenList<C> + Default> Default for Search<C, Q> {
    fn default() -> Self {
        Search::new(Q::default(), 0)
    }
}

impl<C: Cost, Q: OpenList<C>> Search<C, Q> {
    pub fn new(open: Q, vertex_count: u32) -> Self {
        Search { open, nodes: Vec::new(), index: vec![(0, 0); vertex_count as usize], search: 0, last: 0 }
    }

    /// `get_visited_node_count`
    pub fn visited(&self) -> u32 {
        self.nodes.len() as u32
    }

    /// Cost of the way to the vertex looked at last: the goal, if it was found.
    pub fn last_cost(&self) -> C {
        self.nodes.get(self.last as usize).map_or(C::default(), |n| n.g)
    }

    fn begin(&mut self) {
        self.nodes.clear();
        self.search = self.search.wrapping_add(1);
        if self.search == 0 {
            self.index.fill((0, 0));
            self.search = 1;
        }
        self.open.begin();
    }

    fn create(&mut self, id: u32, back: u32, edge: u32, g: C, h: C) {
        let slot = self.nodes.len() as u32;
        self.nodes.push(Node { g, h, id, back, edge });
        // C++ makes the index once and would write past its end if a larger graph came along
        if self.index.len() <= id as usize {
            self.index.resize(id as usize + 1, (0, 0));
        }
        self.index[id as usize] = (self.search, slot);
        self.open.add(slot, g.plus(h));
    }

    /// `find`: runs the search and, if it reached the goal, returns the place of the goal, for
    /// `path`. With an estimate that is always 0 this is `CDijkstra`.
    pub fn find(&mut self, problem: &mut impl Problem<C>) -> Option<u32> {
        self.begin();
        let start = problem.start();
        self.create(start, NIL, 0, C::default(), problem.estimate(start));
        let mut iteration = 0u32;
        while let Some((best, f)) = self.open.take_best() {
            self.last = best;
            let Node { id, g: best_g, .. } = self.nodes[best as usize];
            if problem.is_limit_reached(iteration, self.visited(), f) {
                return None;
            }
            iteration = iteration.wrapping_add(1);
            if problem.is_goal(id) {
                return Some(best);
            }
            self.index[id as usize].1 = NIL;

            for i in 0..problem.neighbours() {
                let Some(id) = problem.neighbour(i) else { continue };
                match self.index.get(id as usize) {
                    Some(&(search, slot)) if search == self.search => {
                        // Closed vertices stay as they are: the estimate is taken to be one that
                        // never makes a later way better (is_metric_euclidian)
                        if slot == NIL {
                            continue;
                        }
                        let node = &mut self.nodes[slot as usize];
                        let g = best_g.plus(problem.cost(i));
                        if node.g > g {
                            node.g = g;
                            node.back = best;
                            node.edge = i;
                            let f = g.plus(node.h);
                            self.open.decrease(slot, f);
                        }
                    }
                    _ => {
                        if !problem.may_enter(id) {
                            continue;
                        }
                        let g = best_g.plus(problem.cost(i));
                        let h = problem.estimate(id);
                        self.create(id, best, i, g, h);
                    }
                }
            }
        }
        None
    }

    /// `get_node_path`: the vertices from the start to the one at `goal`.
    pub fn path(&self, goal: u32, out: &mut Vec<u32>) {
        let from = out.len();
        let mut slot = goal;
        while slot != NIL {
            let node = &self.nodes[slot as usize];
            out.push(node.id);
            slot = node.back;
        }
        out[from..].reverse();
    }

    /// `get_edge_path`: which neighbour was taken at each step, from the goal back to the start.
    pub fn edges_back(&self, goal: u32, out: &mut Vec<u32>) {
        let mut node = &self.nodes[goal as usize];
        while node.back != NIL {
            out.push(node.edge);
            node = &self.nodes[node.back as usize];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list<C: Cost, Q: OpenList<C>>(mut open: Q, values: &[C]) -> Q {
        open.begin();
        for (slot, &f) in values.iter().enumerate() {
            open.add(slot as u32, f);
        }
        open
    }

    fn drain<C: Cost>(mut open: impl OpenList<C>) -> Vec<(u32, C)> {
        let mut out = Vec::new();
        while let Some(best) = open.take_best() {
            out.push(best);
        }
        out
    }

    fn newest_first(values: &[f32]) -> NewestFirst {
        list(NewestFirst::default(), values)
    }

    #[test]
    fn equals_come_out_newest_first() {
        let order = drain(newest_first(&[5.0, 5.0, 1.0, 5.0, 5000.0, 3000.0]));
        assert_eq!(order, [(2, 1.0), (3, 5.0), (1, 5.0), (0, 5.0), (5, 3000.0), (4, 5000.0)]);
    }

    #[test]
    fn lowered_vertices_move() {
        let mut open = newest_first(&[5.0, 5.01, 7.0]);
        open.decrease(2, 5.0);
        assert_eq!(drain(open), [(2, 5.0), (0, 5.0), (1, 5.01)]);
    }

    #[test]
    fn heap_gives_the_lowest() {
        let mut open = list(BinaryHeap::default(), &[5u16, 3, 9, 3, 1, 7, 7, 2, 8]);
        open.decrease(2, 0);
        let order: Vec<u16> = drain(open).iter().map(|v| v.1).collect();
        assert_eq!(order, [0, 1, 2, 3, 3, 5, 7, 7, 8]);
    }

    #[test]
    fn a_new_search_forgets_the_old_one() {
        let mut open = list(newest_first(&[5.0, 6.0]), &[6.0]);
        assert_eq!(open.take_best(), Some((0, 6.0)));
        assert_eq!(open.take_best(), None);
    }
}
