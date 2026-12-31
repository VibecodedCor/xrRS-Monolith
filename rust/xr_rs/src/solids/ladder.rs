//! Ladders: `CClimableObject`. Nothing is seen of them, and only characters touch them. What somebody does on one is in
//! [`crate::physics::ladder`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::entities::fields::{ALifeObjectClimableFields, ShapeFields};
use crate::math::{Matrix, Matrix33, Obb, Vec3};
use crate::physics::ladder::Rungs;
use crate::physics::made;
use crate::whole::{is, Deed, Me, What, Whole};
use core::ffi::c_void;
use core::ptr::{null, null_mut};

pub struct Ladder {
    me: Me,
    rungs: Rungs,
    radius: f32,
    /// `IPHStaticGeomShell`
    shell: *mut c_void,
}

/// A ladder is at least that thick to each side.
const THICK: f32 = 0.2;

/// Which way up a box is, when it is a ladder
struct Upright {
    /// Half its sizes. The smallest one may have grown.
    size: [f32; 3],
    middle: Vec3,
    /// See [`Rungs`]
    axis: Vec3,
    side: Vec3,
    norm: Vec3,
}

impl Upright {
    fn of(at: &Matrix, mut size: [f32; 3]) -> Upright {
        let [x, y, z] = size;
        // From the longest to the shortest. Of two that are the same, which one comes first is as it was.
        let [long, wide, thin] = if x < y {
            if x < z {
                if y < z { [2, 1, 0] } else { [1, 2, 0] }
            } else {
                [1, 0, 2]
            }
        } else if y < z {
            if x > z { [0, 2, 1] } else { [2, 0, 1] }
        } else {
            [0, 1, 2]
        };
        let ways = [at.i, at.j, at.k];
        let (axis, side) = (ways[long].mul(size[long]), ways[wide].mul(size[wide]));
        let mut shift = [0.0; 3];
        if size[thin] < THICK {
            size[thin] = THICK;
            shift[thin] = 1.0;
        }
        let norm = ways[thin].mul(size[thin]);
        // What it grew by is behind it
        let shift = Vec3::new(shift[0], shift[1], shift[2]).mul(THICK);
        let middle = at.c.sub(at.transform_dir(shift));
        let (axis, side) = if axis.y < 0.0 { (axis.neg(), side.neg()) } else { (axis, side) };
        Upright { size, middle, axis, side, norm }
    }
}

unsafe fn appear(l: *mut Ladder, deed: Deed) -> bool {
    let me = (*l).me;
    let record = me.record(deed);
    let rungs = &raw mut (*l).rungs;
    (*rungs).material = me.material(record.of::<ALifeObjectClimableFields>().material.c_str().unwrap_or_default());
    let shape = record.of::<ShapeFields>().shapes.all()[0].data;
    let size = [shape[0][0], shape[1][1], shape[2][2]];
    let larger = |a: f32, b: f32| if a > b { a } else { b };
    (*l).radius = larger(larger(size[0], size[1]), size[2]);
    let is_here = me.usual(deed);
    me.object.show_to_ai(false);

    let up = Upright::of(&me.object.place(), size);
    ((*rungs).axis, (*rungs).side, (*rungs).norm) = (up.axis, up.side, up.norm);
    (*rungs).at = &raw const (*me.object.form()).place;
    (*rungs).holder = me.object.holder();
    me.object.set_position(up.middle);
    let [x, y, z] = up.size;
    let around = Obb { rotate: Matrix33::IDENTITY, translate: Vec3::ZERO, halfsize: Vec3::new(x, y, z) };
    (*l).shell = made::ladder(rungs, &around);
    me.work(false);
    is_here
}

impl Whole for Ladder {
    const IS: u32 = is::WITHOUT_CELLS | is::THOUGHTLESS;

    unsafe fn new(me: Me) -> Ladder {
        let rungs = Rungs { at: null(), axis: Vec3::ZERO, side: Vec3::ZERO, norm: Vec3::ZERO, material: u16::MAX, holder: null_mut() };
        Ladder { me, rungs, radius: 0.0, shell: null_mut() }
    }

    unsafe fn does(l: *mut Ladder, deed: Deed) -> bool {
        let me = (*l).me;
        match deed.what {
            What::Comes => return appear(l, deed),
            What::Goes => {
                me.usual(deed);
                made::free_whole(core::mem::replace(&mut (*l).shell, null_mut()));
            }
            _ => return me.usual(deed),
        }
        true
    }
}

/// `Radius`
impl Ladder {
    pub(crate) fn radius(&self) -> f32 {
        self.radius
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thin_ones_grow_to_the_back() {
        let l = Upright::of(&Matrix::IDENTITY, [0.5, 3.0, 0.1]);
        assert_eq!((l.axis.y, l.side.x, l.norm.z), (3.0, 0.5, 0.2));
        assert!(l.middle.z == -0.2 && l.size[2] == 0.2);
    }
}
