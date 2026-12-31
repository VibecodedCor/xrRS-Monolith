//! What a search knows of a graph whose vertices it finds on the way: `CVertexManagerHashFixed`. For plans
//! ([`crate::stalkers::plans`]).

const BUCKETS: usize = 256;
const NIL: u32 = u32::MAX;

/// Finds stored vertices by their hash.
pub struct Known {
    /// The vertex added last in each bucket.
    heads: [u32; BUCKETS],
    /// For each vertex its hash and the one added before it in the same bucket.
    vertices: Vec<(u32, u32)>,
}

impl Default for Known {
    fn default() -> Self {
        Known { heads: [NIL; BUCKETS], vertices: Vec::new() }
    }
}

impl Known {
    pub fn clear(&mut self) {
        self.heads = [NIL; BUCKETS];
        self.vertices.clear();
    }
    pub fn add(&mut self, hash: u32) -> u32 {
        let id = self.vertices.len() as u32;
        let head = &mut self.heads[hash as usize % BUCKETS];
        self.vertices.push((hash, *head));
        *head = id;
        id
    }
    pub fn find(&self, hash: u32, is_same: impl Fn(u32) -> bool) -> Option<u32> {
        let mut id = self.heads[hash as usize % BUCKETS];
        while id != NIL {
            let (its_hash, next) = self.vertices[id as usize];
            if its_hash == hash && is_same(id) {
                return Some(id);
            }
            id = next;
        }
        None
    }
}
