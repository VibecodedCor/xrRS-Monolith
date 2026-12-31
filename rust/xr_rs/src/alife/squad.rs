//! Squads, which go online and offline as a whole, from `alife_online_offline_group`.
//!
//! Every function takes the lists by their address: while the game answers, it may change them.

use super::host::{Host, Need, Result};
use super::life::{Face, Life, List, Object};
use super::switching;
use super::travel::{self, Movement};

/// The members of a squad by their place in its list, which is in C++ and may change at any time.
#[derive(Clone, Copy)]
struct Members<'a> {
    life: *mut Life,
    squad: Face,
    host: Host<'a>,
}

impl Members<'_> {
    fn count(self) -> Result<u32> {
        self.host.number(Need::MemberCount, self.squad, 0)
    }

    /// None if there is none, or if only its number is known yet, while a game is loaded.
    unsafe fn at(self, i: u32) -> Result<Option<Object>> {
        let id = self.host.number(Need::Member, self.squad, i)?;
        let face = u16::try_from(id).map_or(core::ptr::null_mut(), |id| (*self.life).objects.face(id));
        Ok((!face.is_null()).then(|| (*self.life).object(face)))
    }

    /// Is there anybody who is as far from the player as `is` says?
    unsafe fn any(self, is: impl Fn(f32) -> bool) -> Result<bool> {
        for i in 0..self.count()? {
            if self.at(i)?.is_some_and(|member| is(switching::distance(self.life, member.face))) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// `CSE_ALifeOnlineOfflineGroup::try_switch_online`
///
/// # Safety
/// `life` and the objects in it are valid, and `face` is a squad. That goes for all functions here.
pub unsafe fn try_online(life: *mut Life, face: Face, host: Host) -> Result<()> {
    let members = Members { life, squad: face, host };
    if members.count()? == 0 || !host.is(Need::CanOnline, face)? {
        return Ok(());
    }
    let near = (*life).settings.online_distance;
    if host.is(Need::CanOffline, face)? && !members.any(|distance| distance <= near)? {
        return host.act(Need::FailedOnline, face);
    }
    switching::try_online(life, face, host)
}

/// `CSE_ALifeOnlineOfflineGroup::try_switch_offline`
pub unsafe fn try_offline(life: *mut Life, face: Face, host: Host) -> Result<()> {
    let members = Members { life, squad: face, host };
    if members.count()? == 0 || !host.is(Need::CanOffline, face)? {
        return Ok(());
    }
    let near = (*life).settings.offline_distance;
    if host.is(Need::CanOnline, face)? && members.any(|distance| distance <= near)? {
        return Ok(());
    }
    host.act(Need::SwitchOffline, face)
}

/// `CSE_ALifeOnlineOfflineGroup::switch_online`
pub unsafe fn go_online(life: *mut Life, face: Face, host: Host) -> Result<()> {
    let squad = (*life).object(face);
    let members = Members { life, squad: face, host };
    squad.set_online(true);
    for i in 0..members.count()? {
        if let Some(member) = members.at(i)?.filter(|member| !member.is_online()) {
            host.act(Need::AddOnline, member.face)?;
        }
    }
    host.act(Need::Unschedule, face)?;
    switching::leave(life, face, squad.place(), false, host)
}

/// `CSE_ALifeOnlineOfflineGroup::switch_offline`
pub unsafe fn go_offline(life: *mut Life, face: Face, host: Host) -> Result<()> {
    let squad = (*life).object(face);
    let members = Members { life, squad: face, host };
    squad.set_online(false);
    // The squad goes to a member that is still online: the first may have been moved away.
    let mut to = members.at(0)?;
    for i in 0..members.count()? {
        if let Some(member) = members.at(i)?.filter(|member| member.is_online()) {
            host.act(Need::Synchronize, member.face)?;
            to = Some(member);
            break;
        }
    }
    if let Some(member) = to {
        join(squad, member);
    }
    for i in 0..members.count()? {
        if let Some(member) = members.at(i)?.filter(|member| member.is_online()) {
            host.act(Need::ClearData, member.face)?;
            host.act(Need::RemoveOnline, member.face)?;
        }
    }
    host.act(Need::Schedule, face)?;
    switching::enter(life, face, squad.place(), false, host)
}

/// `CSE_ALifeOnlineOfflineGroup::synchronize_location`
pub unsafe fn synchronize(life: *mut Life, face: Face, host: Host) -> Result<()> {
    let squad = (*life).object(face);
    let members = Members { life, squad: face, host };
    if !squad.is_online() {
        return Ok(());
    }
    for i in 0..members.count()? {
        if let Some(member) = members.at(i)?.filter(|member| member.is_online()) {
            host.act(Need::Synchronize, member.face)?;
        }
    }
    if let Some(commander) = members.at(0)? {
        join(squad, commander);
    }
    Ok(())
}

/// `CSE_ALifeOnlineOfflineGroup::update`
pub unsafe fn update(life: *mut Life, face: Face, movement: *mut Movement, host: Host) -> Result<()> {
    follow_commander(life, face, host)?;
    if (*life).object(face).is_online() || (Members { life, squad: face, host }).count()? == 0 {
        return Ok(());
    }
    host.act(Need::TakeTask, face)?;
    travel::update(life, face, movement, host)?;
    gather(life, face, host)
}

/// An online squad is where its commander is.
unsafe fn follow_commander(life: *mut Life, face: Face, host: Host) -> Result<()> {
    let squad = (*life).object(face);
    if !squad.is_online() {
        return Ok(());
    }
    if let Some(commander) = (Members { life, squad: face, host }).at(0)? {
        // Members are not in the list of the level, so nobody else does this.
        if commander.is_online() {
            host.act(Need::Synchronize, commander.face)?;
        }
        go_to(squad, commander);
    }
    Ok(())
}

/// The members are where their squad is.
unsafe fn gather(life: *mut Life, face: Face, host: Host) -> Result<()> {
    let squad = (*life).object(face);
    let members = Members { life, squad: face, host };
    for i in 0..members.count()? {
        if let Some(member) = members.at(i)? {
            join(member, squad);
        }
    }
    Ok(())
}

/// `CSE_ALifeOnlineOfflineGroup::register_member`
pub unsafe fn add_member(life: *mut Life, face: Face, new: Face, host: Host) -> Result<()> {
    let (squad, member) = ((*life).object(face), (*life).object(new));
    let is_first = Members { life, squad: face, host }.count()? == 0;
    if !member.is_online() && !squad.is_online() {
        switching::leave(life, new, member.place(), true, host)?;
        host.act(Need::Unschedule, new)?;
    } else {
        if !squad.is_online() {
            host.act(Need::SwitchOnline, face)?;
        } else if !member.is_online() {
            host.act(Need::SwitchOnline, new)?;
        }
        (*life).remove(List::Level, member.id());
    }
    host.number(Need::AddMember, face, member.id() as u32)?;
    if is_first {
        go_to(squad, member);
        host.number(Need::StartAtMember, face, member.id() as u32)?;
        switching::place(life, face, host)?;
    }
    Ok(())
}

unsafe fn go_to(who: Object, to: Object) {
    who.set_position(to.position());
    who.set_vertex(to.vertex());
    who.set_place(to.place());
}

unsafe fn join(who: Object, to: Object) {
    go_to(who, to);
    who.set_distance(to.distance());
}
