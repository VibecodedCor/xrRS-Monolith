//! `CGameTask`: what scripts write into a task before they give it to the player: its texts, what ends it, and where its mark is. And what they
//! write into a dialogue that the files leave to them (`CPhraseDialog`): its phrases, which functions and infos these need, and what they do.
//!
//! Tasks are [`crate::quests`], dialogues [`crate::conversations`].

use super::bind::offer::{known, overload, Nothing, Pointer, Text};
use super::bind::whole::Whole;
use super::lua::State;
use crate::conversations::{self, Dialogue, List as Infos, Phrase, Rules};
use crate::interface::shared::RefCell;
use crate::quests::{Line, List, Quest};
use core::ffi::{c_int, c_void, CStr};
use std::ffi::CString;

known!(Quest = "CGameTask@", Dialogue = "CPhraseDialog@", Phrase = "CPhrase@", Rules = "CDialogScriptHelper@");

type Try<T> = Result<T, &'static str>;

/// Where C++ ended the game
unsafe fn of<'a>(quest: *mut Quest) -> Try<&'a Quest> {
    quest.as_ref().ok_or("there is no quest")
}

unsafe fn given(text: Text) -> Option<CString> {
    (!text.0.is_null()).then(|| CStr::from_ptr(text.0).to_owned())
}

unsafe fn write(quest: *mut Quest, which: impl Fn(&Quest) -> &Line, to: Text) -> Try<Nothing> {
    which(of(quest)?).set(given(to));
    Ok(Nothing)
}

/// One more in a list. Without a text it is empty.
unsafe fn add(list: &RefCell<Vec<CString>>, name: Text) -> Nothing {
    list.borrow_mut().push(given(name).unwrap_or_default());
    Nothing
}

unsafe fn change(quest: *mut Quest, how: impl FnOnce(&Quest)) -> Try<Nothing> {
    how(of(quest)?);
    Ok(Nothing)
}

/// Dialogues belong to who talks, and their phrases to them.
unsafe extern "C-unwind" fn never(_: *mut c_void) {}

/// # Safety
/// `types` tells the truth.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_quests(l: *mut State) {
    macro_rules! functions {
        ($kind:ty; $($name:literal => |$q:ident $(, $a:ident: $of:ty)*| $does:expr;)*) => {
            vec![$(($name, vec![overload(|$q: *mut $kind $(, $a: $of)*| unsafe { $does })])),*]
        };
    }
    let functions = functions! { Quest;
        c"set_title" => |q, to: Text| write(q, |q| &q.title, to);
        c"get_title" => |q| of(q).map(|q| q.title.given());
        c"get_id" => |q| of(q).map(|q| q.id.given());
        c"set_id" => |q, to: Text| write(q, |q| &q.id, to);
        c"set_icon_name" => |q, to: Text| write(q, |q| &q.icon, to);
        c"get_icon_name" => |q| of(q).map(|q| q.icon.given());
        c"set_description" => |q, to: Text| write(q, |q| &q.story, to);
        c"set_map_hint" => |q, to: Text| write(q, |q| &q.hint, to);
        c"set_map_location" => |q, to: Text| write(q, |q| &q.place, to);
        c"get_map_location" => |q| of(q).map(|q| q.place.given());

        c"set_priority" => |q, to: c_int| change(q, |q| q.priority.set(to as u32));
        c"get_priority" => |q| of(q).map(|q| f64::from(q.priority.get() as c_int));
        c"set_type" => |q, to: c_int| change(q, |q| q.kind.set(to as u32));
        c"get_type" => |q| of(q).map(|q| f64::from(q.kind.get() as c_int));
        c"set_map_object_id" => |q, to: c_int| change(q, |q| q.object.set(to as u16));
        c"get_map_object_id" => |q| of(q).map(|q| f32::from(q.object.get()));

        c"add_complete_info" => |q, name: Text| of(q).map(|q| add(&q.infos[List::Complete as usize], name));
        c"add_fail_info" => |q, name: Text| of(q).map(|q| add(&q.infos[List::Fail as usize], name));
        c"add_on_complete_info" => |q, name: Text| of(q).map(|q| add(&q.infos[List::OnComplete as usize], name));
        c"add_on_fail_info" => |q, name: Text| of(q).map(|q| add(&q.infos[List::OnFail as usize], name));
        c"add_complete_func" => |q, name: Text| of(q).map(|q| add(&q.functions[List::Complete as usize], name));
        c"add_fail_func" => |q, name: Text| of(q).map(|q| add(&q.functions[List::Fail as usize], name));
        c"add_on_complete_func" => |q, name: Text| of(q).map(|q| add(&q.functions[List::OnComplete as usize], name));
        c"add_on_fail_func" => |q, name: Text| of(q).map(|q| add(&q.functions[List::OnFail as usize], name));

        c"create_map_location" => |q, is_loading: bool| change(q, |q| q.put_on_map(is_loading));
        c"remove_map_locations" => |q, is_gone: bool| change(q, |q| q.leave_map(is_gone));
        c"change_map_location" => |q, kind: Text, object: u16| change(q, |q| q.move_to(given(kind), object));
    };
    Whole::<Quest>::new(c"CGameTask").made_by(Quest::new).functions(functions).register(l, None);

    const NONE: &str = "there is no phrase";
    Whole::<Phrase>::new(c"CPhrase")
        .destroyed_by(never)
        .functions(functions! { Phrase;
            c"GetPhraseScript" => |p| p.as_ref().ok_or(NONE).map(|phrase| Pointer((&raw const phrase.rules).cast_mut()));
        })
        .register(l, None);
    Whole::<Dialogue>::new(c"CPhraseDialog")
        .destroyed_by(never)
        .functions(functions! { Dialogue;
            c"AddPhrase" => |d, text: Text, id: Text, after: Text, goodwill: c_int| d.as_ref().ok_or("there is no dialogue")
                .map(|dialogue| Pointer(conversations::add_phrase(dialogue, text.0, id.0, after.0, goodwill).cast_mut()));
        })
        .register(l, None);
    Whole::<Rules>::new(c"CPhraseScript")
        .destroyed_by(never)
        .functions(functions! { Rules;
            c"AddPrecondition" => |p, name: Text| p.as_ref().ok_or(NONE).map(|all| add(&all.conditions, name));
            c"AddAction" => |p, name: Text| p.as_ref().ok_or(NONE).map(|all| add(&all.actions, name));
            c"AddHasInfo" => |p, name: Text| p.as_ref().ok_or(NONE).map(|all| add(&all.infos[Infos::Needed as usize], name));
            c"AddDontHasInfo" => |p, name: Text| p.as_ref().ok_or(NONE).map(|all| add(&all.infos[Infos::Unwanted as usize], name));
            c"AddGiveInfo" => |p, name: Text| p.as_ref().ok_or(NONE).map(|all| add(&all.infos[Infos::Given as usize], name));
            c"AddDisableInfo" => |p, name: Text| p.as_ref().ok_or(NONE).map(|all| add(&all.infos[Infos::Taken as usize], name));
            c"SetScriptText" => |p, to: Text| p.as_ref().ok_or(NONE).map(|all| {
                *all.text.borrow_mut() = given(to).unwrap_or_default();
                Nothing
            });
        })
        .register(l, None);
}
