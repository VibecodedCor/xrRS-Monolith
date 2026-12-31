//! What a script asks about the class of an object, for whoever writes scripts: `class_info(object)` with its name, a table of what its
//! objects can do, and a list that has only ever had the last of its fields.

use super::class::Class;
use super::offer::{free, known, offer_to_all, only_read, Any, Here, New, Text, With};
use super::registry::of;
use super::whole::Whole;
use crate::scripts::lua::{lua, State};

/// Classes stay as long as Lua does.
#[derive(Clone, Copy)]
struct About(*const Class);
known!(About = "class_info_data@");

/// # Safety
/// `l` is open for classes.
pub unsafe fn offer_about(l: *mut State) {
    let fields = vec![
        only_read(c"name", |it: *mut About| Text(unsafe { (*(*it).0).head.name })),
        only_read(c"methods", |it: *mut About| {
            With(move |l| unsafe {
                lua().kept(l, (*(*it).0).members);
                Here
            })
        }),
        only_read(c"attributes", |it: *mut About| {
            With(move |l| unsafe {
                (lua().createtable)(l, 1, 0);
                let last = (*(*it).0).getters.last();
                if !last.is_null() {
                    (lua().pushnumber)(l, 1.0);
                    (lua().pushstring)(l, last);
                    (lua().rawset)(l, -3);
                }
                Here
            })
        }),
    ];
    Whole::<About>::new(c"class_info_data").fields(fields).register(l, None);
    let class_info = free(|it: Any| unsafe {
        let object = of(it.l).object_at(it.l, it.at);
        if object.is_null() {
            Err("class_info: this is no object of a class")
        } else {
            Ok(New(About((*object).class)))
        }
    });
    offer_to_all(l, &[(c"class_info", class_info)]);
}
