//! The planner classes that scripts derive from: `action_base`, `property_evaluator`, `property_evaluator_const`, `action_planner` and
//! `planner_action`. They are in [`stalkers::thinking`](crate::stalkers::thinking), and the rules in `stalkers/plans.rs`.

use super::bind::offer::{known, marked, offer_to_all, only_read, or_itself, overload, Adopted, Maybe, Nothing, Pointer, Read, Text, There};
use super::bind::whole::{Given, Whole};
use super::calls::{adopt, Script, Theirs};
use super::goals::{offer_goals, Memory, World};
use super::lua::State as Lua;
use super::records::GameObject;
use crate::stalkers::states::Property;
use crate::stalkers::thinking::{open, Action, Evaluator, Planner, PlannerAction, PLANNER_OF_ACTION};
use core::ffi::{c_void, CStr};
use core::ptr::null_mut;

/// An evaluator that always says the same
#[repr(transparent)]
pub struct Constant(Evaluator);
known!(Constant = "CPropertyEvaluatorConst@");

type Npc = Pointer<GameObject>;
type Storage = Pointer<Memory>;

/// What Lua calls when it throws one away that the engine has not got
unsafe extern "C-unwind" fn free_action(at: *mut c_void) {
    Action::free(at.cast())
}
unsafe extern "C-unwind" fn free_planner(at: *mut c_void) {
    Planner::free(at.cast())
}

unsafe fn name<'a>(name: Text) -> &'a CStr {
    if name.0.is_null() {
        c""
    } else {
        CStr::from_ptr(name.0)
    }
}

/// What `action_base` and `planner_action` both have, which the second does in its own way. The marks let it take the place of the first.
macro_rules! deeds {
    ($t:ty, $($action:ident)?) => {
        vec![
            (c"setup", vec![marked(1, or_itself(
                overload(|it: *mut $t, npc: Npc, storage: Storage| {
                    (*it)$(.$action)?.setup(npc.0, storage.0);
                    Nothing
                }),
                overload(|it: *mut $t, npc: Npc, storage: Storage| {
                    (*it)$(.$action)?.setup_itself(npc.0, storage.0);
                    Nothing
                }),
            ))]),
            deeds!(@one $t, $($action)?, c"initialize", initialize, initialize_itself, 2),
            deeds!(@one $t, $($action)?, c"execute", execute, execute_itself, 3),
            deeds!(@one $t, $($action)?, c"finalize", finalize, finalize_itself, 4),
        ]
    };
    (@one $t:ty, $($action:ident)?, $name:literal, $does:ident, $itself:ident, $mark:literal) => {
        ($name, vec![marked($mark, or_itself(
            overload(|it: *mut $t| {
                let _ = (*it)$(.$action)?.$does();
                Nothing
            }),
            overload(|it: *mut $t| {
                let _ = (*it)$(.$action)?.$itself();
                Nothing
            }),
        ))])
    };
}

/// # Safety
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_planners(l: *mut Lua) {
    open(&(*crate::engine_device::data()).time.global_ms);
    offer_goals(l);
    Whole::<Action>::new(c"action_base")
        .destroyed_by(free_action)
        .adopted_by(Some(adopt::<Action>))
        .fields(vec![
            only_read(c"object", |a: *mut Action| Pointer((*a).npc())),
            only_read(c"storage", |a: *mut Action| Pointer((*a).storage())),
        ])
        .made_for_script_by(|| |me| Action::of_script(null_mut(), c"", Script::new(me)))
        .made_for_script_by(|npc: Npc| move |me| Action::of_script(npc.0, c"", Script::new(me)))
        .made_for_script_by(|npc: Npc, called: Text| move |me| Action::of_script(npc.0, name(called), Script::new(me)))
        .functions(vec![
            (c"add_precondition", vec![overload(|a: *mut Action, p: Property| {
                (*a).rules.add(false, p.id, p.value);
                Nothing
            })]),
            (c"add_effect", vec![overload(|a: *mut Action, p: Property| {
                (*a).rules.add(true, p.id, p.value);
                Nothing
            })]),
            (c"remove_precondition", vec![overload(|a: *mut Action, id: u32| {
                (*a).rules.remove(false, id);
                Nothing
            })]),
            (c"remove_effect", vec![overload(|a: *mut Action, id: u32| {
                (*a).rules.remove(true, id);
                Nothing
            })]),
            (c"set_weight", vec![overload(|a: *mut Action, weight: u16| {
                (*a).rules.weight.set(weight);
                Nothing
            })]),
        ])
        .functions(deeds!(Action,))
        .register(l, None);

    Whole::<Evaluator>::new(c"property_evaluator")
        .adopted_by(Some(adopt::<Evaluator>))
        .fields(vec![
            only_read(c"object", |e: *mut Evaluator| Pointer((*e).npc())),
            only_read(c"storage", |e: *mut Evaluator| Pointer((*e).storage())),
        ])
        .made_for_script_by(|| |me| Evaluator::of_script(null_mut(), Script::new(me)))
        .made_for_script_by(|npc: Npc| move |me| Evaluator::of_script(npc.0, Script::new(me)))
        .made_for_script_by(|npc: Npc, _name: Text| move |me| Evaluator::of_script(npc.0, Script::new(me)))
        .functions(vec![
            (c"setup", vec![or_itself(
                overload(|e: *mut Evaluator, npc: Npc, storage: Storage| {
                    (*e).setup(npc.0, storage.0);
                    Nothing
                }),
                overload(|e: *mut Evaluator, npc: Npc, storage: Storage| {
                    (*e).setup_itself(npc.0, storage.0);
                    Nothing
                }),
            )]),
            (c"evaluate", vec![or_itself(
                overload(|e: *mut Evaluator| (*e).evaluate().unwrap_or(false)),
                overload(|e: *mut Evaluator| (*e).evaluate_itself().unwrap_or(false)),
            )]),
        ])
        .register(l, None);

    Whole::<Constant>::new(c"property_evaluator_const")
        .derived_from::<Evaluator>(0)
        .made_there_by(|value: bool| Evaluator::always(value).cast::<Constant>())
        .register(l, None);

    Whole::<Planner>::new(c"action_planner")
        .destroyed_by(free_planner)
        .adopted_by(Some(adopt::<Planner>))
        .fields(vec![
            only_read(c"object", |p: *mut Planner| Pointer((*p).npc())),
            // A copy, which `property_storage` says how to free
            only_read(c"storage", |p: *mut Planner| Given(Box::into_raw(Box::new((*p).storage.copy())))),
        ])
        .made_for_script_by(|| |me| Planner::of_script(Script::new(me)))
        .functions(vec![
            (c"actual", vec![overload(|p: *const Planner| (*p).rules.holds().unwrap_or(false))]),
            (c"setup", vec![or_itself(
                overload(|p: *mut Planner, npc: Npc| {
                    (*p).setup(npc.0);
                    Nothing
                }),
                overload(|p: *mut Planner, npc: Npc| {
                    (*p).setup_itself(npc.0);
                    Nothing
                }),
            )]),
            (c"update", vec![or_itself(
                overload(|p: *mut Planner| {
                    let _ = (*p).update();
                    Nothing
                }),
                overload(|p: *mut Planner| {
                    let _ = (*p).update_itself();
                    Nothing
                }),
            )]),
            (c"add_action", vec![overload(|p: *mut Planner, id: u32, action: Adopted<Action>| {
                (*p).add_action(id, action.0);
                Nothing
            })]),
            (c"remove_action", vec![overload(|p: *mut Planner, id: u32| {
                (*p).remove_action(id);
                Nothing
            })]),
            (c"action", vec![overload(|p: *mut Planner, id: u32| Theirs((*p).action(id)))]),
            (c"add_evaluator", vec![overload(|p: *mut Planner, id: u32, evaluator: Adopted<Evaluator>| {
                (*p).add_evaluator(id, evaluator.0);
                Nothing
            })]),
            (c"remove_evaluator", vec![overload(|p: *mut Planner, id: u32| {
                (*p).remove_evaluator(id);
                Nothing
            })]),
            (c"evaluator", vec![overload(|p: *mut Planner, id: u32| {
                let evaluator = (*p).rules.evaluator(id).ok_or("the planner has no evaluator for this property");
                evaluator.map(|evaluator| Theirs(evaluator.cast::<Evaluator>()))
            })]),
            (c"current_action_id", vec![overload(|p: *const Planner| f64::from((*p).rules.action.get()))]),
            (c"current_action", vec![overload(|p: *mut Planner| Theirs((*p).action((*p).rules.action.get())))]),
            (c"initialized", vec![overload(|p: *const Planner| (*p).rules.is_running.get())]),
            (c"set_goal_world_state", vec![overload(|p: *mut Planner, target: There<Pointer<World>>| {
                (*p).rules.set_target((*target.0 .0).share());
                Nothing
            })]),
            (c"clear", vec![overload(|p: *mut Planner| {
                (*p).clear();
                Nothing
            })]),
        ])
        .register(l, None);

    Whole::<PlannerAction>::new(c"planner_action")
        .derived_from::<Planner>(PLANNER_OF_ACTION)
        .derived_from::<Action>(0)
        .destroyed_by(free_action)
        .adopted_by(Some(adopt::<Action>))
        .made_for_script_by(|| |me| PlannerAction::of_script(null_mut(), c"", Script::new(me)))
        .made_for_script_by(|npc: Npc| move |me| PlannerAction::of_script(npc.0, c"", Script::new(me)))
        .made_for_script_by(|npc: Npc, called: Text| move |me| PlannerAction::of_script(npc.0, name(called), Script::new(me)))
        .functions(deeds!(PlannerAction, action))
        .functions(vec![(c"weight", vec![or_itself(
            overload(|a: *const PlannerAction, to: Read<World>, from: Read<World>| f64::from((*a).action.weigh((*to.0).list(), (*from.0).list()))),
            overload(|a: *const PlannerAction, _to: Maybe<World>, _from: Maybe<World>| {
                f64::from((*a).action.rules.weight.get())
            }),
        )])])
        .register(l, None);

    offer_to_all(l, &[(c"cast_planner", super::bind::offer::free(|action: Pointer<Action>| {
        Theirs(if action.0.is_null() { null_mut() } else { (*action.0).planner().cast_mut() })
    }))]);
}
