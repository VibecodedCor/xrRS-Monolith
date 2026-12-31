//! Parts of models with bones: their vertices as in the file, their indices, the bones that move them, and which way
//! they are drawn. Made once for each kind of model, and in one place as long as a model of that kind is there.
//!
//! X-Ray had this in `CSkeletonX::_Load` and `_DuplicateIndices`, and in `src/xrCPU_Pipe`.

use super::model_verts::{by_links, corners, move_verts, pack, used_bones, Moved, SIZES};
use super::skin::Bones;
use core::ptr::null;
use std::collections::hash_map::{Entry, HashMap};
use std::hash::{DefaultHasher, Hasher};
use std::sync::{Arc, Mutex, Weak};

/// Which way a part is drawn. As the enum in `CSkeletonX`; the ways of 1 to 4 bones for a vertex follow [`ONE_BONE`].
const ON_CPU: u32 = 0;
pub(super) const ONE_BONE: u32 = 1;

/// What a part is made of. Never changes.
pub struct Part {
    /// `vertBoned1W` to `vertBoned4W`, as `links` says
    pub verts: *const u8,
    pub indices: *const u16,
    /// How many bones move a vertex, 1 to 4
    pub links: u32,
    pub vert_count: u32,
    pub index_count: u32,
    /// `RM_` in `CSkeletonX`
    pub way: u32,
    /// For [`ONE_BONE`] the bone, otherwise how many matrices the graphics card needs
    pub way_bones: u32,
    // What the pointers above point to
    _verts: Option<Arc<Block>>,
    _indices: Option<Arc<Block>>,
    /// Those that move it, in the order they first appear
    bones: Vec<u16>,
}

// SAFETY: the pointers are to memory that the part owns and nobody writes to.
unsafe impl Send for Part {}
unsafe impl Sync for Part {}

/// Memory that parts share if they have the same in it: many models differ in their pictures only.
struct Block(Box<[u64]>, usize);

impl Block {
    fn new(bytes: &[u8]) -> Self {
        let mut words = vec![0u64; bytes.len().div_ceil(8)].into_boxed_slice();
        for (word, bytes) in words.iter_mut().zip(bytes.chunks(8)) {
            let mut all = [0; 8];
            all[..bytes.len()].copy_from_slice(bytes);
            *word = u64::from_ne_bytes(all);
        }
        Self(words, bytes.len())
    }
    fn bytes(&self) -> &[u8] {
        // Safety: the words hold at least so many bytes.
        unsafe { core::slice::from_raw_parts(self.0.as_ptr().cast(), self.1) }
    }
}

#[derive(Default)]
struct Store {
    blocks: Option<HashMap<u64, Vec<Weak<Block>>>>,
    count: usize,
    /// When there are so many, those that nobody has any more are taken out.
    clean_at: usize,
}

static STORE: Mutex<Store> = Mutex::new(Store { blocks: None, count: 0, clean_at: 0 });

fn hash(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    hasher.write(bytes);
    hasher.finish()
}

/// `None` if there is nothing to keep
fn keep(bytes: &[u8]) -> Option<Arc<Block>> {
    if bytes.is_empty() {
        return None;
    }
    let key = hash(bytes);
    let mut store = STORE.lock().unwrap_or_else(|e| e.into_inner());
    let Store { blocks, count, clean_at } = &mut *store;
    let blocks = blocks.get_or_insert_default();
    if *count >= *clean_at {
        blocks.retain(|_, same| {
            same.retain(|block| block.strong_count() > 0);
            !same.is_empty()
        });
        *count = blocks.values().map(Vec::len).sum();
        *clean_at = *count * 2 + 256;
    }
    let same = match blocks.entry(key) {
        Entry::Occupied(e) => e.into_mut(),
        Entry::Vacant(e) => e.insert(Vec::new()),
    };
    if let Some(block) = same.iter().filter_map(Weak::upgrade).find(|block| block.bytes() == bytes) {
        return Some(block);
    }
    let block = Arc::new(Block::new(bytes));
    same.push(Arc::downgrade(&block));
    *count += 1;
    Some(block)
}

/// `OGF_VERTEXFORMAT_FVF_1L` to `4L`, or simply the number
pub(super) fn links_of(format: u32) -> Option<u32> {
    const FVF: u32 = 0x1207_1980;
    const FORMATS: [u32; 4] = [FVF, FVF.wrapping_mul(2), FVF.wrapping_mul(4), FVF.wrapping_mul(5)];
    match format {
        1..=4 => Some(format),
        _ => FORMATS.iter().position(|&f| f == format).map(|i| i as u32 + 1),
    }
}

impl Part {
    /// `most_bones`: the highest number of a bone that the graphics card takes.
    ///
    /// # Safety
    /// `verts` must have `count` vertices of the format.
    unsafe fn new(format: u32, verts: *const u8, count: u32, indices: &[u16], most_bones: u32) -> Option<Self> {
        let links = links_of(format)?;
        let bones = by_links!(links, used_bones)(verts, count);
        let last = bones.iter().copied().max().map_or(0, u32::from);
        let (way, way_bones) = if let (1, &[only]) = (links, &bones[..]) {
            (ONE_BONE, u32::from(only))
        } else if last <= most_bones {
            (ONE_BONE + links, last + 1)
        } else {
            (ON_CPU, 0)
        };
        let bytes = |p: *const u8, n: usize| if n == 0 { &[][..] } else { core::slice::from_raw_parts(p, n) };
        let verts = keep(bytes(verts, count as usize * SIZES[links as usize - 1]));
        let kept = keep(bytes(indices.as_ptr().cast(), size_of_val(indices)));
        let start = |block: &Option<Arc<Block>>| block.as_ref().map_or(null(), |b| b.0.as_ptr());
        Some(Self {
            verts: start(&verts).cast(),
            indices: start(&kept).cast(),
            links,
            vert_count: count,
            index_count: indices.len() as u32,
            way,
            way_bones,
            _verts: verts,
            _indices: kept,
            bones,
        })
    }

    /// `indices` as in a file, where they may be at an odd address.
    ///
    /// # Safety
    /// As before
    pub(super) unsafe fn read(format: u32, verts: *const u8, count: u32, indices: &[u8], most_bones: u32) -> Option<Self> {
        let indices: Vec<_> = indices.chunks_exact(2).map(|i| u16::from_le_bytes([i[0], i[1]])).collect();
        Self::new(format, verts, count, &indices, most_bones)
    }
    /// Those that move it
    pub(super) fn bones(&self) -> &[u16] {
        &self.bones
    }
    /// The vertices are moved by the processor.
    pub(super) fn is_moved_here(&self) -> bool {
        self.way == ON_CPU
    }
    /// Which shaders it gets, see `Visual::skinning`
    pub(super) fn skinning(&self) -> i32 {
        self.way as i32 - 1
    }
    /// The vertices for the graphics card, as `vertHW_1W` to `vertHW_4W`
    pub(super) fn packed(&self) -> Vec<u8> {
        const SIZES: [usize; 4] = [36, 44, 44, 40];
        let mut to = vec![0u8; SIZES[self.links as usize - 1] * self.vert_count as usize];
        // SAFETY: there is room for all, and the part has as many vertices as it says.
        unsafe { by_links!(self.links, pack)(self.verts, self.vert_count, to.as_mut_ptr().cast()) }
        to
    }
    /// Moves `count` vertices with the bones, as `vertRender`. Only writes to `to`. Stops at a bone that does not exist.
    ///
    /// # Safety
    /// `to` needs room for `count`.
    pub(super) unsafe fn move_to(&self, count: u32, bones: &Bones, to: *mut Moved) {
        let _ = by_links!(self.links, move_verts)(self.verts, count.min(self.vert_count), bones, to);
    }

    /// Some of its triangles, with vertices as rays want them. None at all if there are more bones than a byte can count.
    pub(super) fn for_rays(&self, [first, count]: [u32; 2]) -> super::rays::shapes::Mesh {
        let (first, bones) = (first as usize, self.bones.iter().copied().max().map_or(0, |b| u32::from(b) + 1));
        let indices = self.indices().get(first..first + count as usize / 3 * 3).unwrap_or(&[]);
        if bones > 256 || indices.iter().any(|&i| u32::from(i) >= self.vert_count) {
            return Default::default();
        }
        // SAFETY: the part has as many vertices as it says.
        let corners = unsafe { by_links!(self.links, corners)(self.verts, self.vert_count) };
        super::rays::shapes::Mesh { corners, indices: indices.to_vec(), bones }
    }
    pub fn indices(&self) -> &[u16] {
        if self.index_count == 0 {
            return &[];
        }
        // Safety: see `new`.
        unsafe { core::slice::from_raw_parts(self.indices, self.index_count as usize) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vertex(bone: u8) -> [u8; 60] {
        let mut v = [0; 60];
        v[56] = bone;
        v
    }

    #[test]
    fn ways() {
        let make = |bones: &[u8], most| unsafe {
            let verts: Vec<u8> = bones.iter().flat_map(|&b| vertex(b)).collect();
            Part::new(0x1207_1980, verts.as_ptr(), bones.len() as u32, &[0], most).unwrap()
        };
        let way = |p: &Part| (p.way, p.way_bones, p.bones.len());
        assert_eq!(way(&make(&[90, 90], 77)), (ONE_BONE, 90, 1));
        assert_eq!(way(&make(&[3, 77, 3], 77)), (ONE_BONE + 1, 78, 2));
        assert_eq!(way(&make(&[3, 78, 3], 77)), (ON_CPU, 0, 2));
        assert_eq!(way(&make(&[], 77)), (ONE_BONE + 1, 1, 0));
        assert!(unsafe { Part::new(5, null(), 0, &[], 77) }.is_none());
    }

    #[test]
    fn same_vertices_once() {
        let verts = [vertex(1), vertex(2)].concat();
        let make = |indices| unsafe { Part::new(1, verts.as_ptr(), 2, indices, 77) }.unwrap();
        let (a, b) = (make(&[0, 1, 0]), make(&[1, 0, 1]));
        assert!(a.verts == b.verts && a.indices != b.indices);
        assert_eq!(b.indices(), [1, 0, 1]);
        let gone = Arc::downgrade(a._indices.as_ref().unwrap());
        drop(a);
        assert_eq!((gone.strong_count(), b._verts.as_ref().map(Arc::strong_count)), (0, Some(1)));
    }
}
