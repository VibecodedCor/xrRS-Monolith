//! What scripts bind to an object of the game (`object_binder`), and effects that they put on the picture (`effector`). Whoever makes one
//! is a script, so what the engine does itself is all that is left when a script has no function of its own.

use super::calls::{adopt, Function, Script, Scripted};
use super::engine::engine;
use super::errors::Kind;
use super::bind::object::Object;
use super::bind::offer::{known, only_read, Answer, overload, replaceable, Nothing, Pointer, Text, With};
use super::bind::weak::Weak;
use super::bind::whole::Whole;
use super::lua::{lua, State};
use super::readers::Reader;
use super::records::{GameObject, Picture};
use crate::entities::fields::Entity;
use crate::net_packet::NetPacket;
use crate::camera::Effect as Look;
use crate::camera_lists::{self, ffi as pictures};
use crate::engine_device;
use crate::view_effects::PictureEffect;
use core::ffi::{c_void, CStr};

/// `CScriptBinderObject`: hears what happens to an object of the game. All that it does itself is nothing.
pub struct Binder {
    script: Script,
    npc: *mut GameObject,
}

/// `CScriptEffector`: how the picture looks is what its function `process` says.
pub struct Effect {
    script: Script,
    kind: i32,
    /// Seconds
    life: f32,
}

/// `CSE_ALifeObject`
pub struct Server([u8; 0]);
known!(Binder = "CScriptBinderObject@", Effect = "CScriptEffector@", Server = "CSE_ALifeObject@");

impl Effect {
    /// `CPPEffectorCustom`: is there more to come?
    unsafe extern "C-unwind" fn look(who: *mut c_void, to: &mut Look) -> bool {
        let me = &*who.cast::<Effect>();
        me.life > 0.0 && me.script.ask(c"process", (Pointer((&raw mut *to).cast::<Picture>()),))
    }
    /// What the engine does itself
    unsafe fn process(me: *mut Effect) -> bool {
        (*me).life -= (*engine_device::data()).time.delta;
        true
    }
    unsafe fn start(me: *mut Effect) {
        let does = Box::new(PictureEffect::Script(crate::view_effects::Script::new(Self::look, me.cast())));
        let work = pictures::xr_rs_picture_work_new((*me).kind, (*me).life, does, None);
        if let Some(cameras) = camera_lists::of_player() {
            cameras.add_picture(work);
        }
    }
    unsafe fn finish(me: *mut Effect) {
        if let Some(cameras) = camera_lists::of_player() {
            pictures::xr_rs_cameras_picture_remove(cameras, (*me).kind);
        }
    }
}
impl Drop for Effect {
    fn drop(&mut self) {
        // SAFETY: it is asked for nothing after that.
        unsafe { pictures::xr_rs_cameras_picture_gone((&raw mut *self).cast()) }
    }
}
impl Scripted for Effect {
    fn script(&self) -> &Script {
        &self.script
    }
}

impl Scripted for Binder {
    fn script(&self) -> &Script {
        &self.script
    }
}

/// An object of the server as a script knows it: the one that it has made, or that of the engine
struct Record {
    at: *mut Server,
    script: *const *const Weak,
}

impl Answer for Record {
    unsafe fn give(self, l: *mut State) -> i32 {
        match self.script.as_ref() {
            Some(script) if !self.at.is_null() => (**script).get(l),
            _ => return Pointer(self.at).give(l),
        }
        1
    }
}

/// Has the function that the configs name bind something to an object.
///
/// # Safety
/// The object is there, and scripts are.
pub unsafe fn make(object: *mut GameObject, function: &CStr) {
    let name = function.to_bytes();
    match Function::find(name) {
        Some(bind) => bind.call((Pointer(object),)),
        None => engine().script_log(Kind::Error, &[b"function ", name, b" is not loaded!"].concat()),
    }
}

/// What happens to the object. It is there, and so is what the binder is told of.
#[allow(clippy::missing_safety_doc)]
impl Binder {
    pub unsafe fn reinit(&self) {
        self.script.call(c"reinit", ());
    }

    pub unsafe fn reload(&self, section: Text) {
        self.script.call(c"reload", (section,));
    }

    /// Whether it does
    pub unsafe fn comes(&self, known: &Entity) -> bool {
        let known = Record { at: known.face().cast(), script: known.own_script() };
        self.script.ask(c"net_spawn", (known,))
    }

    pub unsafe fn goes(&self) {
        self.script.call(c"net_destroy", ());
    }

    pub unsafe fn update(&self, milliseconds: u32) {
        self.script.call(c"update", (f64::from(milliseconds),));
    }

    pub unsafe fn save(&self, packet: *mut NetPacket) {
        self.script.call(c"save", (Pointer(packet),));
    }

    pub unsafe fn load(&self, from: *mut Reader) {
        self.script.call(c"load", (Pointer(from),));
    }

    pub unsafe fn is_saved(&self) -> bool {
        self.script.ask(c"net_save_relevant", ())
    }
}

/// The engine has the object in the first place from now on.
unsafe fn give_to_engine(l: *mut State) {
    (*(lua().touserdata)(l, 1).cast::<Object>()).give_to_engine();
}

/// # Safety
/// `l` is the state of the scripts.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_bound(l: *mut State) {
    type B = *mut Binder;
    Whole::<Binder>::new(c"object_binder")
        .adopted_by(Some(adopt::<Binder>))
        .fields(vec![only_read(c"object", |b: B| Pointer((*b).npc))])
        .made_for_script_by(|npc: Pointer<GameObject>| move |me| Box::into_raw(Box::new(Binder { script: Script::new(me), npc: npc.0 })))
        .functions(vec![
            (c"reinit", vec![replaceable(overload(|_: B| Nothing))]),
            (c"reload", vec![replaceable(overload(|_: B, _section: Text| Nothing))]),
            (c"net_spawn", vec![replaceable(overload(|_: B, _object: Pointer<Server>| true))]),
            (c"net_destroy", vec![replaceable(overload(|_: B| Nothing))]),
            (c"net_import", vec![replaceable(overload(|_: B, _packet: Pointer<NetPacket>| Nothing))]),
            (c"net_export", vec![replaceable(overload(|_: B, _packet: Pointer<NetPacket>| Nothing))]),
            (c"update", vec![replaceable(overload(|_: B, _milliseconds: u32| Nothing))]),
            (c"save", vec![replaceable(overload(|_: B, _packet: Pointer<NetPacket>| Nothing))]),
            (c"load", vec![replaceable(overload(|_: B, _reader: Pointer<Reader>| Nothing))]),
            (c"net_save_relevant", vec![replaceable(overload(|_: B| false))]),
            // The engine never calls it.
            (c"net_Relcase", vec![replaceable(overload(|_: B, _npc: Pointer<GameObject>| Nothing))]),
        ])
        .register(l, None);

    type E = *mut Effect;
    Whole::<Effect>::new(c"effector")
        .adopted_by(Some(adopt::<Effect>))
        .made_for_script_by(|kind: i32, seconds: f32| move |me| Box::into_raw(Box::new(Effect { script: Script::new(me), kind, life: seconds })))
        .functions(vec![
            (c"start", vec![overload(|e: E| {
                With(move |l| {
                    give_to_engine(l);
                    Effect::start(e);
                    Nothing
                })
            })]),
            (c"finish", vec![overload(|e: E| {
                With(move |l| {
                    give_to_engine(l);
                    Effect::finish(e);
                    Nothing
                })
            })]),
            (c"process", vec![replaceable(overload(|e: E, _picture: Pointer<Picture>| Effect::process(e)))]),
        ])
        .register(l, None);
}
