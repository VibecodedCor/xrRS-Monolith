//! The lists of a picture: everything that is drawn, once [`super::level_lists`] and [`super::moving_lists`]
//! have found it. Was `R_dsgraph::DynamicSceneRgraph`.

use super::choice::{List, Pass, Place};
use super::draw_list::VisualPtr;
use super::drawing::{Item, Packet};
use super::level_lists::QUEUES;
use crate::math::Matrix;
use core::ffi::c_void;

/// The lists of the level. Another thread can fill it while the rest is filled.
#[derive(Default)]
pub struct LevelFrame {
    lists: [Vec<Item>; List::LEVEL],
    pub(super) queues: [Vec<Packet>; QUEUES],
    /// `mapLOD`: pictures of distant trees
    pub(super) trees: Vec<Item>,
}
impl LevelFrame {
    #[inline(always)]
    pub(super) fn list(&mut self, list: List) -> &mut Vec<Item> {
        &mut self.lists[list as usize]
    }
    /// All but the trees
    pub(super) fn clear(&mut self) {
        self.lists.iter_mut().for_each(Vec::clear);
        self.queues.iter_mut().for_each(Vec::clear);
    }
}
/// The rest of them
#[derive(Default)]
pub struct ThingFrame {
    lists: [Vec<Item>; List::ALL.len() - List::LEVEL],
    pub(super) queues: [Vec<Packet>; QUEUES],
}
impl ThingFrame {
    #[inline(always)]
    pub(super) fn list(&mut self, list: List) -> &mut Vec<Item> {
        &mut self.lists[list as usize - List::LEVEL]
    }
    pub(super) fn clear(&mut self) {
        self.lists.iter_mut().for_each(Vec::clear);
        self.queues.iter_mut().for_each(Vec::clear);
    }
}

/// Something that moves, of which a part is drawn.
#[derive(Clone, Copy)]
pub struct Thing {
    pub(super) object: *mut c_void,
    /// Of C++, there until everything is drawn
    pub(super) xform: *const Matrix,
    pub(super) fov: f32,
    pub(super) tag: u32,
}
impl Thing {
    /// The level itself
    pub(super) const LEVEL: Thing = Thing { object: core::ptr::null_mut(), xform: core::ptr::null(), fov: 0.0, tag: 0 };

    #[inline(always)]
    pub(super) fn item(&self, visual: VisualPtr, size: f32, p: &Place) -> Item {
        Item {
            key: p.key,
            size,
            object: self.object,
            visual: visual.cast_mut(),
            matrix: self.xform.cast(),
            element: p.element as *const c_void,
            fov: p.fov,
            tag: p.tag,
        }
    }
    #[inline(always)]
    pub(super) fn packet(&self, visual: VisualPtr, size: f32, element: usize, pass: &Pass) -> Packet {
        let item = Item {
            key: 0.0,
            size,
            object: self.object,
            visual: visual.cast_mut(),
            matrix: self.xform.cast(),
            element: element as *const c_void,
            fov: self.fov,
            tag: self.tag,
        };
        Packet {
            key: pass.key[0],
            key_low: pass.key[1],
            item,
            state: pass.state as _,
            geometry_shader: pass.geometry as _,
            hull_shader: pass.hull as _,
            domain_shader: pass.domain as _,
            vertex_shader: pass.vertex as _,
            pixel_shader: pass.pixel as _,
            constants: pass.constants as _,
            textures: pass.textures as _,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_list_has_its_place() {
        assert!(List::ALL.iter().enumerate().all(|(i, &list)| list as usize == i));
        let (mut level, mut things) = (LevelFrame::default(), ThingFrame::default());
        for list in List::ALL {
            let all = if list.is_level() { level.list(list) } else { things.list(list) };
            all.push(Thing::LEVEL.item(core::ptr::null(), 0.0, &Place { element: 0, key: 0.0, fov: 0.0, tag: 0, list }));
            assert_eq!(all.len(), 1);
        }
    }
}
