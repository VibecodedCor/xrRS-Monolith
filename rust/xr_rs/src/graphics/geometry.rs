//! How vertices lie in memory, and buffers of vertices with that: the same ones are given out again. Ported from `SDeclaration` and
//! `SGeometry` (`SH_Atomic.h`, `Shader.h`), `CResourceManager::_CreateDecl` and `CreateGeom`, and the functions of D3DX that they used.

use super::backend::Renderer;
use super::resources::Contents;
use super::shader_make::{xr_rs_shader_vertices, Element11, Element9};
use super::shared::{same_or_new, ByContent, Held, Shared, Tables};
use crate::gpu::dx11::binding::{xr_rs_layouts_delete, xr_rs_layouts_new, Layouts};
use crate::gpu::dx11::context::Object;
use std::ptr::null_mut;
use std::sync::atomic::AtomicU32;

/// `SDeclaration`
#[repr(C)]
pub struct Declaration {
    references: AtomicU32,
    /// One for each way in which vertex shaders read them
    pub(super) layouts: *mut Layouts,
    // The rest is only for Rust.
    elements: Vec<Element11>,
}
impl Declaration {
    fn of(format: &[Element9]) -> Held<Declaration> {
        let used = format.iter().take_while(|e| !e.is_end());
        let content: Vec<u64> = used.map(Element9::number).collect();
        let mut elements = Vec::with_capacity(content.len());
        // SAFETY: there is room for so many, and all of them are written.
        unsafe {
            xr_rs_shader_vertices(format.as_ptr(), content.len() as u32, elements.as_mut_ptr());
            elements.set_len(content.len());
        }
        same_or_new(&content, Declaration { references: 1.into(), layouts: null_mut(), elements }).0
    }
}
impl Shared for Declaration {
    fn count(&self) -> &AtomicU32 {
        &self.references
    }
    fn leave(&self, tables: &mut Tables) {
        tables.declarations.remove(self as *const _ as usize);
    }
    fn end(&mut self) {
        // SAFETY: they are this one's.
        unsafe { xr_rs_layouts_delete(self.layouts) };
    }
}
impl ByContent for Declaration {
    fn table(tables: &mut Tables) -> &mut Contents {
        &mut tables.declarations
    }
    fn begin(&mut self, _: &mut Tables) {
        self.layouts = xr_rs_layouts_new(self.elements.as_ptr().cast(), self.elements.len() as u32);
    }
}

/// `SGeometry`. The buffers belong to somebody else.
#[repr(C)]
pub struct Geometry {
    references: AtomicU32,
    pub(super) declaration: Held<Declaration>,
    pub(super) vertices: Object,
    pub(super) indices: Object,
    pub(super) stride: u32,
}
impl Geometry {
    fn content(&self) -> [u64; 4] {
        [self.declaration.at() as u64, self.vertices as u64, self.indices as u64, self.stride.into()]
    }
    pub(super) fn of(format: &[Element9], vertices: Object, indices: Object) -> Held<Geometry> {
        let new = Geometry { references: 1.into(), declaration: Declaration::of(format), vertices, indices, stride: Element9::size_together(format, 0) };
        same_or_new(&new.content(), new).0
    }
}
impl Shared for Geometry {
    fn count(&self) -> &AtomicU32 {
        &self.references
    }
    fn leave(&self, tables: &mut Tables) {
        tables.geometries.remove(self as *const _ as usize);
    }
}
impl ByContent for Geometry {
    fn table(tables: &mut Tables) -> &mut Contents {
        &mut tables.geometries
    }
}

/// The buffers that are filled anew all the time were made again: whoever drew from an old one draws from the new one.
/// # Safety
/// Nobody draws.
pub(super) unsafe fn new_streams() {
    let card = Renderer::game();
    Tables::with(|tables| {
        for geometry in tables.geometries.in_order() {
            let g = &mut *(geometry as *mut Geometry);
            g.vertices = card.buffer_now(g.vertices);
            g.indices = card.buffer_now(g.indices);
            tables.geometries.add(geometry, &g.content());
        }
    })
}

/// `D3DXDeclaratorFromFVF`: what lies in a vertex, from the old way to say it. None for what D3DX refuses.
pub(super) fn from_old(format: u32) -> Option<Vec<Element9>> {
    // D3DFVF_
    const PLACE: u32 = 0x400E;
    const LAST_BYTES: u32 = 0x1000;
    const LAST_COLOR: u32 = 0x8000;
    let [float3, float4, color, bytes] = [2, 3, 4, 5];
    // D3DDECLUSAGE_
    let [position, weight, bones, normal, size, texcoord, position_t, colors] = [0, 1, 2, 3, 4, 5, 9, 10];

    if format & 0x4001 != 0 && format & PLACE != 0x4002 || format & 0x2000 != 0 {
        return None;
    }
    let mut all = Vec::new();
    let mut at = 0;
    let mut add = |kind: u8, usage: u8, index: u8| {
        all.push(Element9::new(at, kind, usage, index));
        at += all.last().map_or(0, Element9::size) as u16;
    };
    match format & PLACE {
        0 => {}
        2 => add(float3, position, 0),
        4 => add(float4, position_t, 0),
        0x4002 => add(float4, position, 0),
        blended if blended <= 0xE => {
            add(float3, position, 0);
            let mut weights = (blended - 4) / 2;
            let last = format & (LAST_BYTES | LAST_COLOR);
            weights -= u32::from(last != 0);
            if weights == 5 {
                return None;
            }
            if weights > 0 {
                add(weights as u8 - 1, weight, 0);
            }
            if last != 0 {
                add(if last & LAST_COLOR != 0 { color } else { bytes }, bones, 0);
            }
        }
        _ => return None,
    }
    for (flag, kind, usage, index) in [(0x10, float3, normal, 0), (0x20, 0, size, 0), (0x40, color, colors, 0), (0x80, color, colors, 1)] {
        if format & flag != 0 {
            add(kind, usage, index);
        }
    }
    let places = format >> 8 & 0xF;
    if places > 8 {
        return None;
    }
    for i in 0..places {
        // Two numbers, three, four or one
        add([1, 2, 3, 0][(format >> (16 + 2 * i) & 3) as usize], texcoord, i as u8);
    }
    all.push(Element9::END);
    Some(all)
}

// ---- C interface, only for rigs: xr_rs_shaders.h of oracle/common/last_layers.sh ----

/// Counted for the caller
/// # Safety
/// `format` ends with `D3DDECL_END`. The buffers stay as long as anybody draws with this.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_geometry_get(format: *const Element9, vertices: Object, indices: Object) -> *mut Geometry {
    let count = (0..).find(|&i| (*format.add(i)).is_end()).unwrap_or(0) + 1;
    Geometry::of(core::slice::from_raw_parts(format, count), vertices, indices).give()
}
/// # Safety
/// It is a living one, and the count was the caller's.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_geometry_drop(geometry: *mut Geometry) {
    drop(Held::over(geometry));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(format: u32) -> Vec<(u16, u8, u8, u8)> {
        let mut all = from_old(format).unwrap();
        assert!(all.pop().unwrap().is_end());
        all.iter().map(Element9::parts).collect()
    }

    /// Those of `FVF.h`, as D3DX gives them
    #[test]
    fn old_formats() {
        assert_eq!(all(0x42), [(0, 2, 0, 0), (12, 4, 10, 0)]);
        assert_eq!(all(0x102), [(0, 2, 0, 0), (12, 1, 5, 0)]);
        assert_eq!(all(0x142), [(0, 2, 0, 0), (12, 4, 10, 0), (16, 1, 5, 0)]);
        assert_eq!(all(0x244), [(0, 3, 9, 0), (16, 4, 10, 0), (20, 1, 5, 0), (28, 1, 5, 1)]);
        assert_eq!(all(0x112), [(0, 2, 0, 0), (12, 2, 3, 0), (24, 1, 5, 0)]);
        assert_eq!(all(0x1118), [(0, 2, 0, 0), (12, 0, 1, 0), (16, 5, 2, 0), (20, 2, 3, 0), (32, 1, 5, 0)]);
        assert_eq!(all(0x10142), [(0, 2, 0, 0), (12, 4, 10, 0), (16, 2, 5, 0)]);
    }
}
