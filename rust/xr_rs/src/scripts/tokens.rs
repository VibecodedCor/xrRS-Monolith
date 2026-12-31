//! Words that stand for numbers in configs (`token_list`, for `ini_file:r_token`), and lists of words (`rtoken_list`), which are classes of
//! Rust. Before: `script_token_list.cpp` and `script_rtoken_list.h`.

use super::bind::offer::{fields, known, overload, Answer, Argument, Nothing, Text, Value};
use super::bind::whole::Whole;
use super::lua::State;
use core::ffi::{c_int, CStr};
use std::collections::HashSet;
use std::ffi::CString;
use std::sync::{Mutex, PoisonError};

#[derive(Default)]
pub struct TokenList(Vec<(CString, i32)>);
known!(TokenList = "CScriptTokenList@", Token = "xr_token@", Words = "CScriptRTokenList@");

/// Words by their place
#[derive(Default)]
pub struct Words(Vec<Option<CString>>);

impl TokenList {
    fn id(&self, name: &CStr) -> Option<i32> {
        self.0.iter().find(|token| token.0.as_c_str() == name).map(|token| token.1)
    }

    /// The number of a value in a config, where large and small letters are the same. 0 for one that is not in the list
    pub fn read(&self, value: &[u8]) -> i32 {
        self.0.iter().find(|token| token.0.as_bytes().eq_ignore_ascii_case(value)).map_or(0, |token| token.1)
    }
}

/// `xr_token`. No function takes one.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Token {
    name: Kept,
    id: i32,
}

/// A text that stays for good, once for all who have it. In C++ it was that of a script, which was gone some time.
#[derive(Clone, Copy)]
#[repr(transparent)]
struct Kept(Text);

impl Argument for Kept {
    unsafe fn fits(l: *mut State, i: c_int) -> c_int {
        Text::fits(l, i)
    }
    unsafe fn get(l: *mut State, i: c_int) -> Self {
        static ALL: Mutex<Option<HashSet<&'static CStr>>> = Mutex::new(None);
        let text = Text::get(l, i);
        if text.0.is_null() {
            return Self(text);
        }
        let text = CStr::from_ptr(text.0);
        let mut all = ALL.lock().unwrap_or_else(PoisonError::into_inner);
        let all = all.get_or_insert_default();
        let there = all.get(text).copied().unwrap_or_else(|| {
            let new: &'static CStr = Box::leak(text.into());
            all.insert(new);
            new
        });
        Self(Text(there.as_ptr()))
    }
}

impl Value for Kept {
    unsafe fn show(self, l: *mut State) {
        self.0.give(l);
    }
}

unsafe fn text<'a>(text: Text) -> Option<&'a CStr> {
    (!text.0.is_null()).then(|| CStr::from_ptr(text.0))
}

type List = *mut TokenList;

unsafe fn word(words: *mut Words, at: u32) -> Option<Text> {
    let words = &(*words).0;
    words.get(at as usize)?.as_ref().map(|word| Text(word.as_ptr()))
}

/// # Safety
/// These are what C++ calls the two types.
pub unsafe fn register(l: *mut State) {
    Whole::<Token>::new(c"token")
        .made_by(|| Token { name: Kept(Text(core::ptr::null())), id: 0 })
        .fields(fields!(Token; c"name" => name, c"id" => id))
        .register(l, None);
    Whole::<TokenList>::new(c"token_list")
        .made_by(TokenList::default)
        .functions(vec![
            (c"add", vec![overload(|list: List, name: Text, id: i32| match text(name) {
                Some(name) => {
                    (*list).0.push((name.into(), id));
                    Ok(Nothing)
                }
                None => Err("token_list:add: there is no name"),
            })]),
            // C++ took another one away, or ended the game, if there was no such name.
            (c"remove", vec![overload(|list: List, name: Text| {
                let list = &mut (*list).0;
                if let Some(at) = list.iter().position(|token| text(name) == Some(&token.0)) {
                    list.remove(at);
                }
                Nothing
            })]),
            (c"clear", vec![overload(|list: List| {
                (*list).0.clear();
                Nothing
            })]),
            (c"id", vec![overload(|list: List, name: Text| text(name).and_then(|name| (*list).id(name)).map(f64::from))]),
            (c"name", vec![overload(|list: List, id: i32| (*list).0.iter().find(|token| token.1 == id).map(|token| Text(token.0.as_ptr())))]),
        ])
        .register(l, None);
}

/// # Safety
/// This is what C++ calls the type.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_words(l: *mut State) {
    Whole::<Words>::new(c"rtoken_list")
        .made_by(Words::default)
        .functions(vec![
            (c"add", vec![overload(|words: *mut Words, word: Text| {
                (*words).0.push(text(word).map(Into::into));
                Nothing
            })]),
            (c"remove", vec![overload(|words: *mut Words, at: u32| {
                if (at as usize) < (*words).0.len() {
                    (*words).0.remove(at as usize);
                }
                Nothing
            })]),
            (c"clear", vec![overload(|words: *mut Words| {
                (*words).0.clear();
                Nothing
            })]),
            (c"count", vec![overload(|words: *mut Words| (*words).0.len() as f64)]),
            (c"get", vec![overload(|words: *mut Words, at: u32| word(words, at))]),
        ])
        .register(l, None);
}
