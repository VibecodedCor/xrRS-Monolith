//! What makes the objects of all classes, in a level and on the server, and what scripts add to that: classes whose objects they make
//! themselves (`object_factory` in `class_registrator.script`). Was `CObjectFactory`. The classes are listed in [`class_list`](super::class_list).
//!
//! Original code by Dmitriy Iassenev (GSC Game World), used under the terms in `License.txt` (keep the notice, no commercial use).

use super::bind::call::call_script;
use super::bind::offer::{known, offer_to_all, free, overload, Adopted, Answer, Argument, Known, Nothing, Pointer, Text};
use super::bind::whole::Whole;
use super::class_list::{Class, ClassId, ClassList, NONE};
use super::engine::engine;
use super::errors::Kind;
use super::level_classes::offer_numbers;
use super::lua::{lua, State, USERDATA};
use super::windows::{face, ScriptDialog};
use crate::alife::game::{has_section, line_in};
use crate::configs::stop;
use crate::core_math::class_of;
use crate::entities::calls::NoArguments;
use crate::entities::fields::{AbstractFields, Entity};
use crate::entities::body;
use crate::entities::kinds::Kind as ServerKind;
use crate::interface::window_tree::Face;
use crate::object::kinds::KINDS;
use crate::object::{made, Object};
use core::ffi::{c_char, c_int, CStr};
use core::ptr::null_mut;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

/// `DLL_Pure`, `CSE_Abstract`
pub struct Pure([u8; 0]);
pub struct ServerObject([u8; 0]);
/// The factory itself, of which scripts only have the address
pub struct Factory([u8; 0]);
known!(Pure = "DLL_Pure@", ServerObject = "CSE_Abstract@", Factory = "CObjectFactory@");

/// The classes of a script, for objects in a level and on the server: where Lua keeps them. They are never given back, because Lua may have
/// ended before.
type OfScript = [c_int; 2];

struct Classes {
    list: ClassList,
    of_scripts: Vec<OfScript>,
}
// SAFETY: the names in the list stay for good
unsafe impl Send for Classes {}

static CLASSES: Mutex<Option<Classes>> = Mutex::new(None);
/// For scripts, which want an address
static FACTORY: Factory = Factory([]);

fn classes() -> MutexGuard<'static, Option<Classes>> {
    CLASSES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Does something with the classes, which come at the first need.
fn with<R>(work: impl FnOnce(&mut Classes) -> R) -> R {
    let is_new = {
        let mut now = classes();
        let is_new = now.is_none();
        now.get_or_insert_with(|| Classes { list: ClassList::new(), of_scripts: Vec::new() });
        is_new
    };
    if is_new {
        // Scripts begin, if they have not, and with them their classes come.
        // SAFETY: nothing is locked, so that they can add them.
        unsafe { crate::ai_space::xr_rs_ai_begin() };
    }
    work(classes().as_mut().expect("the classes are there"))
}

/// The class of the first id that is not smaller. The game does not notice if it is another one.
fn find(id: ClassId) -> Option<(Class, Option<OfScript>)> {
    let found = with(|all| {
        let class = all.list.at(id)?;
        Some((class, usize::try_from(class.maker).ok().map(|maker| all.of_scripts[maker])))
    });
    if found.is_none() {
        stop(b"There is no class with this id");
    }
    found
}

/// The number that scripts have for a class
pub fn number_of(id: ClassId) -> i32 {
    with(|all| all.list.place_of(id)) as i32
}

/// Calls the class of a script, which makes an object. The engine takes it over.
unsafe fn made_by<T: Known>(class: c_int, with: impl Answer) -> *mut T {
    let l = engine().vm();
    lua().kept(l, class);
    let given = with.give(l);
    call_script(l, given, 1);
    let at = (lua().gettop)(l);
    if Adopted::<T>::fits(l, at) < 0 {
        stop(b"A class of a script has made something else than the engine wants");
        return null_mut();
    }
    let made = Adopted::<T>::get(l, at).0;
    lua().pop(l, 1);
    made
}

fn missing(class: &Class, other_side: u8, side: &str) {
    // SAFETY: the name stays for good.
    let name = unsafe { CStr::from_ptr(class.name) }.to_string_lossy();
    if other_side == NONE {
        stop(format!("games of several players are not part of the engine any more: {name}").as_bytes());
    }
    stop(format!("Cannot instantiate {side} object, because {side} class is not declared!").as_bytes());
}

/// An object for a level
///
/// # Safety
/// The game has begun, and nothing is borrowed that scripts could change. That goes for all functions here.
pub(crate) unsafe fn make_client_object(id: ClassId) -> Option<Object> {
    let (class, of_script) = find(id)?;
    if let Some([client, _]) = of_script {
        let made = Object::new(made_by::<Pure>(client, NoArguments).cast())?;
        made::is_of_class(made, id);
        return Some(made);
    }
    if class.client != NONE {
        let (kind, gun) = KINDS[usize::from(class.client)];
        return Some(made::make(id, kind, gun));
    }
    missing(&class, class.server, "client");
    None
}

/// The first dialog of the main menu, which a script makes. None if no script has it
pub unsafe fn start_dialog() -> Face {
    let of_script = find(id_of(b"MAIN_MNU")).and_then(|(_, of_script)| of_script);
    of_script.map_or(Face::NONE, |[client, _]| face(made_by::<ScriptDialog>(client, NoArguments)))
}

/// `F_entity_Create`: an object for the server, null if there is no such section
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_make_server_object(section: *const c_char) -> *mut AbstractFields {
    let name = CStr::from_ptr(section).to_bytes();
    if !has_section(name) {
        return null_mut();
    }
    let Some(class) = line_in(name, b"class") else {
        stop(&[b"Can't find variable class in [", name, b"]"].concat());
        return null_mut();
    };
    let Some((class, of_script)) = find(id_of(class)) else { return null_mut() };
    if let Some([_, server]) = of_script {
        let made = made_by::<ServerObject>(server, Text(section)).cast::<AbstractFields>();
        return if made.is_null() { made } else { Entity::new(made).init() };
    }
    if class.server != NONE {
        return Entity::new(body::make(ServerKind::ALL[class.server as usize], CStr::from_ptr(section), null_mut())).init();
    }
    missing(&class, class.client, "server");
    null_mut()
}

/// `TEXT2CLSID`
pub fn id_of(name: &[u8]) -> ClassId {
    class_of(&name[..name.len().min(8)])
}

/// Scripts begin anew: their classes go, and the list is made again when somebody needs it.
#[no_mangle]
pub extern "C" fn xr_rs_object_classes_forget() {
    drop(classes().take());
}

/// The number that scripts have for a class
pub fn xr_rs_object_class_number(id: ClassId) -> i32 {
    number_of(id)
}

// ---- scripts ----

unsafe fn text<'a>(name: Text) -> &'a CStr {
    if name.0.is_null() { c"" } else { CStr::from_ptr(name.0) }
}

/// Lua keeps the class of a script.
unsafe fn class_of_script(name: Text) -> Option<c_int> {
    let name = text(name).to_bytes();
    if engine().find(name, USERDATA) {
        return Some(lua().keep(engine().vm()));
    }
    engine().script_log(Kind::Error, &[b"Cannot register class ", name].concat());
    None
}

unsafe fn add(client: Text, server: Text, id: Text, name: Text) {
    let Some(client) = class_of_script(client) else { return };
    let Some(server) = class_of_script(server) else { return };
    with(|all| {
        all.of_scripts.push([client, server]);
        all.list.add(id_of(text(id).to_bytes()), text(name), all.of_scripts.len() as i32 - 1);
    });
}

/// `object_factory`, which scripts get when they begin, and `get_object_factory()`
///
/// # Safety
/// The classes of the engine are being offered.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_offer_object_factory(l: *mut State) {
    type F = *const Factory;
    Whole::<Factory>::new(c"object_factory")
        .functions(vec![
            (
                c"register",
                vec![
                    overload(|_: F, client: Text, server: Text, id: Text, name: Text| unsafe {
                        add(client, server, id, name);
                        Nothing
                    }),
                    overload(|_: F, class: Text, id: Text, name: Text| unsafe {
                        add(class, class, id, name);
                        Nothing
                    }),
                ],
            ),
            (c"script_clsid", vec![overload(|_: F, id: Text| f64::from(number_of(id_of(unsafe { text(id) }.to_bytes()))))]),
        ])
        .register(l, None);
    offer_to_all(l, &[(c"get_object_factory", free(|| Pointer(factory())))]);
}

/// Null while there is none
fn factory() -> *mut Factory {
    if classes().is_some() { (&raw const FACTORY).cast_mut() } else { null_mut() }
}

/// Puts the factory on the stack.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_object_factory_push(l: *mut State) {
    with(|_| ());
    Pointer(factory()).give(l);
}

/// Scripts have given all their classes: now these have their numbers.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_object_factory_numbers() {
    let names: Vec<_> = with(|all| all.list.names().collect());
    offer_numbers(engine().vm(), &names);
}
