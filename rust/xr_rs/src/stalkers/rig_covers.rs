//! Only for the rigs `navigation` and `rules` (`smartcover`), whose C++ of before still puts smart covers together by hand.
//! In the game [`cover_tables`](super::cover_tables) reads them.
use super::smart_covers::*;
use crate::rules::smart_covers::{is_inside, Shape};
use crate::math::{Matrix, Vec3};
use core::ptr::null;
use std::rc::Rc;

macro_rules! entries {
    ($(fn $name:ident($($arg:ident: $type:ty),*) $(-> $result:ty)? $body:block)*) => {$(
        /// # Safety
        /// What is passed is from here and still there, and every other pointer is good for the call.
        #[no_mangle]
        pub unsafe extern "C" fn $name($($arg: $type),*) $(-> $result)? $body
    )*};
}

type Acts = Vec<Act>;

/// Keeps everything
#[derive(Default)]
pub struct Store(std::cell::RefCell<Vec<Rc<Description>>>);

unsafe fn list<'a, T>(first: *const T, count: u32) -> &'a [T] {
    if count == 0 { &[] } else { core::slice::from_raw_parts(first, count as usize) }
}

fn acts(to: &mut Description) -> Option<&mut Acts> {
    to.loopholes.last_mut().map(|loophole| &mut loophole.acts)
}

entries! {
    fn xr_rs_smart_store_new() -> *mut Store {
        Box::into_raw(Box::default())
    }
    fn xr_rs_smart_store_free(store: *mut Store) {
        drop(Box::from_raw(store))
    }
    fn xr_rs_smart_store_add(store: &Store, new: *mut Description) -> *const Description {
        let mut new = *Box::from_raw(new);
        new.open_doors();
        let new = Rc::new(new);
        let place = Rc::as_ptr(&new);
        store.0.borrow_mut().push(new);
        place
    }
    fn xr_rs_smart_begin(name: Name) -> *mut Description {
        Box::into_raw(Box::new(Description::new(name)))
    }
    fn xr_rs_smart_add_loophole(to: &mut Description, outline: &Outline) -> u32 {
        to.add_loophole(outline)
    }
    fn xr_rs_smart_add_way(to: &mut Description, from: Name, loophole: Name, cost: f32) -> *mut Vec<Box<Passage>> {
        to.add_way(from, loophole, cost)
    }
    fn xr_rs_smart_loophole_count(of: &Description) -> u32 {
        of.loopholes.len() as u32
    }
    fn xr_rs_smart_loophole(of: &Description, i: u32) -> *const Loophole {
        of.loopholes.get(i as usize).map_or(null(), |loophole| &**loophole)
    }
    // Finds the cheapest way and writes its stops. Returns how many there are, or -1.
    fn xr_rs_smart_way_pretend(of: &Description, from: Name, to: Name, stops: *mut Name) -> i32 {
        let Some((path, _)) = of.route(Stop::At(from), Stop::At(to)) else { return -1 };
        for (i, stop) in path.iter().enumerate() {
            if let Stop::At(name) = *stop {
                stops.add(i).write(name);
            }
        }
        path.len() as i32
    }
    fn xr_rs_smart_is_inside(cover: *const Matrix, shapes: *const Shape, count: u32, position: *const Vec3) -> i32 {
        is_inside(&cover.read_unaligned(), list(shapes, count), position.read_unaligned()).into()
    }
}
