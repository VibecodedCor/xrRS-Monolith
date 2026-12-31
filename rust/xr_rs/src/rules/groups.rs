//! Groups of a squad: who leads, who shares what everybody has seen, and when stalkers think together. From
//! `group_hierarchy_holder.cpp`, `squad_hierarchy_holder.cpp`, `agent_manager.cpp` and
//! `agent_manager_properties.cpp`.

use super::{questions, Game};

questions! {
    /// What the rules ask of the game. "He" is the one who joins or leaves.
    pub enum Ask {
        // ---- the group ----
        IsEmpty,
        MakeLists,
        DropLists,
        AddHim,
        RemoveHim,
        MemberCount,
        /// (member)
        IsMemberAlive,
        /// (member)
        MemberLeads,
        HasLeader,
        NobodyLeads,

        // ---- him ----
        IsAlive,
        IsLeader,
        Leads,
        IsStalker,
        /// Can he see, hear and be hit like a creature?
        HasSenses,
        ShareLists,
        UnshareLists,

        // ---- the squad ----
        HasSquadLeader,
        IsSquadLeader,
        LeadsSquad,
        FindLeader,
        /// The leader of the group leads the squad.
        LeaderLeadsSquad,
        FindSquadLeader,
        NobodyLeadsSquad,
        GroupCount,
        /// (group)
        HasGroupLeader,
        /// (group)
        GroupLeadsSquad,

        // ---- stalkers who think together ----
        HasManager,
        MakeManager,
        DropManager,
        AddToManager,
        RemoveFromManager,
        IsManagerEmpty,
    }
}

/// `CGroupHierarchyHolder::update_leader`: the first who is alive.
pub fn find_leader(game: Game<Ask>) {
    game.act(Ask::NobodyLeads, 0);
    for i in 0..game.number(Ask::MemberCount) {
        if game.of(Ask::IsMemberAlive, i) {
            game.act(Ask::MemberLeads, i);
            return;
        }
    }
}

/// `CSquadHierarchyHolder::update_leader`: that of the first group that has one.
pub fn find_squad_leader(game: Game<Ask>) {
    game.act(Ask::NobodyLeadsSquad, 0);
    for i in 0..game.number(Ask::GroupCount) {
        if game.of(Ask::HasGroupLeader, i) {
            game.act(Ask::GroupLeadsSquad, i);
            return;
        }
    }
}

/// `CGroupHierarchyHolder::register_member`
pub fn join(game: Game<Ask>) {
    if game.is(Ask::IsEmpty) {
        game.act(Ask::MakeLists, 0);
    }
    game.act(Ask::AddHim, 0);
    if !game.is(Ask::HasLeader) && game.is(Ask::IsAlive) {
        game.act(Ask::Leads, 0);
        if !game.is(Ask::HasSquadLeader) {
            game.act(Ask::LeadsSquad, 0);
        }
    }
    if !game.is(Ask::HasManager) && game.is(Ask::IsStalker) {
        game.act(Ask::MakeManager, 0);
    }
    if game.is(Ask::HasManager) {
        game.act(Ask::AddToManager, 0);
    }
    if game.is(Ask::HasSenses) {
        game.act(Ask::ShareLists, 0);
    }
}

/// `CGroupHierarchyHolder::unregister_member`
pub fn leave(game: Game<Ask>) {
    game.act(Ask::RemoveHim, 0);
    if game.is(Ask::HasLeader) && game.is(Ask::IsLeader) {
        game.act(Ask::FindLeader, 0);
        if game.is(Ask::IsSquadLeader) {
            let next = if game.is(Ask::HasLeader) { Ask::LeaderLeadsSquad } else { Ask::FindSquadLeader };
            game.act(next, 0);
        }
    }
    if game.is(Ask::HasManager) {
        game.act(Ask::RemoveFromManager, 0);
        if game.is(Ask::IsManagerEmpty) {
            game.act(Ask::DropManager, 0);
        }
    }
    if game.is(Ask::IsEmpty) {
        game.act(Ask::DropLists, 0);
    }
    if game.is(Ask::HasSenses) {
        game.act(Ask::UnshareLists, 0);
    }
}

/// `CAgentManager::update`: is it time to think together again?
pub fn is_due(last: u32, pause: u32, now: u32) -> bool {
    now > last && now - last >= pause
}

