//! A picture that shows a model of a thing (`CUI3dStatic`). How it is drawn is in [`crate::gear::icon_windows`].

use crate::object::Object;
use crate::scripts::bind::offer::Pointer;
use crate::scripts::owners::given;
use super::native;
use super::own::{Base, Held, Own};
use super::page::Kind;
use super::shared::Rc;
use super::window_tree::Face;
use core::ffi::c_void;
use crate::gear::icon_windows::{xr_rs_icon_object, xr_rs_icon_draw, xr_rs_icon_free, xr_rs_icon_new, Icon};

struct ModelIcon(*mut Icon);

impl Own for ModelIcon {
    unsafe fn draw(&self, _base: Base) {
        xr_rs_icon_draw(&*self.0);
    }
}
impl Drop for ModelIcon {
    fn drop(&mut self) {
        // SAFETY: nobody else has it, and its window goes after this
        unsafe { xr_rs_icon_free(self.0) }
    }
}

pub(super) unsafe fn new(w: Face) -> *mut Held {
    Held::new(Kind::Model, Rc::new(ModelIcon(xr_rs_icon_new(w))))
}
/// What a [`Kind::Model`] shows
pub unsafe fn icon<'a>(w: Face) -> &'a Icon {
    let own = Held::own::<ModelIcon>(native::held(w));
    &*own.0
}
/// It shows an object of the game, as scripts have it. Null: none
pub unsafe fn show_object(w: Face, of_scripts: *mut c_void) {
    let object = given(Pointer(of_scripts.cast())).ok().and_then(|object| Object::new(object.cast()));
    xr_rs_icon_object(icon(w), object);
}
