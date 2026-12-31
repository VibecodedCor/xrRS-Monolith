//! How objects come into the offline world and leave it, and what becomes of what they carry when
//! they go online and offline: from `alife_simulator_base2`, `alife_simulator_base`,
//! `alife_trader_abstract` and `alife_dynamic_object`.
//!
//! Every function takes the lists by their address: while the game answers, it may change them.

use super::host::{Host, Need, Result};
use super::life::{Face, Life, List};
use super::switching;

/// `INVALID_STORY_ID`
const NO_STORY: u32 = u32::MAX;

/// `CALifeSimulatorBase::register_object`. `is_new`: it is not among the objects yet. `is_told`: the
/// object gets to know it, which it does not while a game is loaded.
///
/// # Safety
/// `life` and the objects in it are valid. That goes for all functions here.
pub unsafe fn register(life: *mut Life, face: Face, is_new: bool, is_told: bool, host: Host) -> Result<()> {
    let object = (*life).object(face);
    host.act(Need::TellBefore, face)?;
    if is_new && !(*life).objects.add(object.id(), face) {
        host.act(Need::NumberTaken, face)?;
    }
    switching::place(life, face, host)?;
    host.act(Need::Schedule, face)?;
    let story = object.story();
    if story != NO_STORY && !(*life).add_story(story, face) {
        host.act(Need::StoryTaken, face)?;
    }
    host.act(Need::SetUp, face)?;
    if host.is(Need::IsCarried, face)? {
        host.act(Need::AttachToParent, face)?;
    }
    if is_told {
        host.act(Need::TellRegistered, face)?;
    }
    Ok(())
}

/// `CALifeSimulatorBase::unregister_object`. `is_offline`: what it was carried by lets go of it as one
/// does offline.
pub unsafe fn unregister(life: *mut Life, face: Face, is_offline: bool, host: Host) -> Result<()> {
    let object = (*life).object(face);
    host.act(Need::TellUnregistered, face)?;
    if host.is(Need::IsCarried, face)? {
        let place = (*life).object((*life).objects.face(object.parent())).place();
        if is_offline {
            switching::enter(life, face, place, true, host)?;
        } else {
            object.set_place(place);
            (*life).enter_level(face);
        }
        host.number(Need::DetachFromParent, face, is_offline as u32)?;
    }
    host.number(Need::Unschedule, face, 1)?;
    let id = object.id();
    (*life).remove(List::Objects, id);
    let story = object.story();
    if story != NO_STORY && !(*life).remove_story(story) {
        host.act(Need::NoSuchStory, face)?;
    }
    host.act(Need::LeaveLists, face)?;
    if !object.is_online() {
        switching::leave(life, face, object.place(), true, host)?;
    } else if !object.is_attached() {
        (*life).remove(List::Level, id);
    }
    Ok(())
}

/// `CALifeSimulatorBase::release`: the object goes, and first whatever it carries. `is_destroyed`: so
/// does the server's part of it.
pub unsafe fn release(life: *mut Life, face: Face, is_destroyed: bool, host: Host) -> Result<()> {
    // all of them now, because every one that goes is taken off the list
    let count = host.number(Need::ChildCount, face, 0)?;
    let children = (0..count).map(|i| host.number(Need::Child, face, i)).collect::<Result<Vec<u32>>>()?;
    for id in children {
        let child = (*life).objects.face(id as u16);
        if child.is_null() {
            host.number(Need::NoSuchChild, face, id)?;
        } else {
            release(life, child, is_destroyed, host)?;
        }
    }
    unregister(life, face, is_destroyed, host)?;
    (*life).object(face).set_alive_offline(false);
    if is_destroyed {
        host.act(Need::Destroy, face)?;
    }
    Ok(())
}

/// `add_online_impl` and `CSE_ALifeInventoryBox::add_online`: what an object carries goes online with
/// it. `is_updated`: the object itself leaves the offline lists. `is_box`: there is nothing but items.
pub unsafe fn children_online(life: *mut Life, face: Face, is_updated: bool, is_box: bool, host: Host) -> Result<()> {
    let object = (*life).object(face);
    for i in 0..host.number(Need::ChildCount, face, 0)? {
        let id = host.number(Need::Child, face, i)? as u16;
        if !is_box && (*life).actor.is_some_and(|actor| (*life).object(actor).id() == id) {
            continue;
        }
        let child = (*life).objects.face(id);
        if child.is_null() || !host.is(Need::IsItem, child)? {
            if is_box {
                host.number(Need::NotAnItem, face, id as u32)?;
            }
            continue;
        }
        let item = (*life).object(child);
        host.act(Need::LeaveServer, child)?;
        item.set_position(object.position());
        item.set_vertex(object.vertex());
        host.act(Need::EnterServer, child)?;
        item.set_online(true);
    }
    if is_updated {
        host.act(Need::Unschedule, face)?;
        switching::leave(life, face, object.place(), false, host)?;
    }
    Ok(())
}

/// `add_offline_impl` and `CSE_ALifeInventoryBox::add_offline`. The server has taken the `children`
/// from the object already.
pub unsafe fn children_offline(life: *mut Life, face: Face, children: &[u16], is_updated: bool, host: Host) -> Result<()> {
    for &id in children {
        let child = (*life).objects.face(id);
        if child.is_null() {
            host.number(Need::NoSuchChild, face, id as u32)?;
            continue;
        }
        let item = (*life).object(child);
        item.set_online(false);
        host.act(Need::KeepNumber, child)?;
        if !host.is(Need::CanSave, child)? {
            release(life, child, true, host)?;
            continue;
        }
        host.act(Need::ClearData, child)?;
        switching::enter(life, child, item.place(), false, host)?;
        switching::leave(life, child, item.place(), true, host)?;
        host.number(Need::TakeChild, face, id as u32)?;
    }
    if is_updated {
        host.act(Need::Schedule, face)?;
        switching::enter(life, face, (*life).object(face).place(), false, host)?;
    }
    Ok(())
}
