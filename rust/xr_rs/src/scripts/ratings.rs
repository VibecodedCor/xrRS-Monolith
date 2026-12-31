//! How somebody, a weapon or a chance is rated, for scripts that ask by the name of the rating (`cef_storage`). Was in
//! `src/xrGame/ef_storage_script.cpp`. Who rates is in [`crews::ratings`](crate::crews::ratings).
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::bind::offer::{free, known, offer_to_all, overload, Pointer, Text};
use super::bind::whole::Whole;
use super::bound::Server;
use super::engine::engine;
use super::errors::Kind as Line;
use super::lua::State;
use super::objects::there;
use super::records::GameObject;
use crate::crews::{record_of, ratings::{judge, Away, Here, Judge}};
use crate::entities::fields::{AbstractFields, Entity};
use crate::entities::kinds::Kind as Record;
use crate::object::{Kind, Object};
use core::ffi::CStr;
use core::ptr::null_mut;

known!(Judge = "CEF_Storage@");

/// Whom it is about, the enemy, and the item of each. All may be null.
type Four<T> = [*mut T; 4];
type S = *const Judge;
type N = Pointer<GameObject>;
type O = Pointer<Server>;

unsafe fn say(what: &[&[u8]]) -> f32 {
    engine().script_log(Line::Error, &what.concat());
    0.0
}

/// By the name, if everybody it is about can be rated. Else 0, and a line for those who look for errors
unsafe fn rate(judge: &Judge, name: Text, stranger: Option<&[u8]>) -> f32 {
    let name = CStr::from_ptr(name.0);
    let Some(number) = judge.find(name) else {
        return say(&[b"Cannot find evaluation function ", name.to_bytes()]);
    };
    match stranger {
        Some(stranger) => say(&[b"object ", stranger, b" cannot be rated!"]),
        None => judge.rate(number),
    }
}

unsafe fn here(s: S, name: Text, four: Four<GameObject>) -> f32 {
    let four = four.map(|one| there(one).and_then(|object| Object::new(object.cast())));
    let [him, enemy, item, enemy_item] = four;
    let judge = &*s;
    judge.begin(false);
    let stranger = [him, enemy].into_iter().flatten().find(|one| !one.is(Kind::EntityAlive));
    let stranger = stranger.map(|one| one.name());
    if stranger.is_none() {
        *judge.here() = Here { him, enemy, item, enemy_item };
    }
    rate(judge, name, stranger.as_ref().map(|name| name.c_str().unwrap_or_default().to_bytes()))
}

unsafe fn offline(s: S, name: Text, four: Four<Server>) -> f32 {
    let [him, enemy, item, enemy_item] = four.map(|one| (!one.is_null()).then(|| Entity::new(record_of(one.cast()))));
    let judge = &*s;
    judge.begin(true);
    let stranger = [him, enemy].into_iter().flatten().find(|one| !one.is(Record::ALifeSchedulable));
    if stranger.is_none() {
        *judge.away() = Away { him, enemy, item, enemy_item };
    }
    let name_of = |one: Entity| {
        let name = one.of::<AbstractFields>().name_replace;
        if name.is_null() { &b""[..] } else { CStr::from_ptr(name).to_bytes() }
    };
    rate(judge, name, stranger.map(name_of))
}

pub(super) unsafe fn offer(l: *mut State) {
    Whole::<Judge>::new(c"cef_storage")
        .functions(vec![(c"evaluate", vec![
            overload(|s: S, name: Text, a: N| here(s, name, [a.0, null_mut(), null_mut(), null_mut()])),
            overload(|s: S, name: Text, a: N, b: N| here(s, name, [a.0, b.0, null_mut(), null_mut()])),
            overload(|s: S, name: Text, a: N, b: N, c: N| here(s, name, [a.0, b.0, c.0, null_mut()])),
            overload(|s: S, name: Text, a: N, b: N, c: N, d: N| here(s, name, [a.0, b.0, c.0, d.0])),
            overload(|s: S, name: Text, a: O| offline(s, name, [a.0, null_mut(), null_mut(), null_mut()])),
            overload(|s: S, name: Text, a: O, b: O| offline(s, name, [a.0, b.0, null_mut(), null_mut()])),
            overload(|s: S, name: Text, a: O, b: O, c: O| offline(s, name, [a.0, b.0, c.0, null_mut()])),
            overload(|s: S, name: Text, a: O, b: O, c: O, d: O| offline(s, name, [a.0, b.0, c.0, d.0])),
        ])])
        .register(l, None);
    offer_to_all(l, &[(c"ef_storage", free(|| Pointer(core::ptr::from_ref(judge()).cast_mut())))]);
}
