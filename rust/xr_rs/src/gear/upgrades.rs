//! The tree of upgrades: which one an item may get, and which ones lie on the way to it.
//! `inventory::upgrade::Manager` and what it is made of, and the upgrades of `CInventoryItem`.
//!
//! Every upgrade and group has a number that is its place in the lists here. Items are the roots of the tree and count as
//! upgrades. [`crate::items::upgrade_tree`] makes it from the configs and knows the names.

use core::cell::Cell;

/// No upgrade.
pub const NONE: u32 = u32::MAX;

/// `UpgradeStateResult`
pub mod state {
    pub const OK: u32 = 0;
    pub const UNKNOWN: u32 = 1;
    pub const INSTALLED: u32 = 2;
    pub const PARENTS: u32 = 3;
    pub const GROUP: u32 = 4;
    pub const MONEY: u32 = 5;
    pub const QUEST: u32 = 6;
}
use state::*;

#[derive(Debug, Default)]
struct Upgrade {
    /// The first one with this name. A config may name an upgrade in several groups.
    name: u32,
    /// The group it is in, or [`NONE`] for an item.
    group: u32,
    is_known: bool,
    /// The window shows it as one on the way to where the mouse is.
    is_shown: Cell<bool>,
    /// Its place in the window.
    place: (i32, i32),
    /// The groups it leads to.
    leads_to: Vec<u32>,
    /// Of an item: all that can be installed.
    contains: Vec<u32>,
}

#[derive(Debug, Default)]
struct Group {
    /// The upgrades that lead to it. One from the group of each must be there before one of these.
    parents: Vec<u32>,
    /// Only one of these can be installed.
    members: Vec<u32>,
}

#[derive(Debug, Default)]
pub struct Tree {
    upgrades: Vec<Upgrade>,
    groups: Vec<Group>,
}

fn add_once(list: &mut Vec<u32>, number: u32) -> bool {
    let is_new = !list.contains(&number);
    if is_new {
        list.push(number);
    }
    is_new
}

impl Tree {
    fn add(&mut self, upgrade: Upgrade) -> u32 {
        self.upgrades.push(upgrade);
        self.upgrades.len() as u32 - 1
    }

    pub fn add_item(&mut self) -> u32 {
        let name = self.upgrades.len() as u32;
        self.add(Upgrade { name, group: NONE, is_known: true, ..Default::default() })
    }

    /// `same`: another one with this name, or [`NONE`].
    pub fn add_upgrade(&mut self, group: u32, same: u32) -> u32 {
        let name = if same == NONE { self.upgrades.len() as u32 } else { self.at(same).name };
        let number = self.add(Upgrade { name, group, ..Default::default() });
        self.groups[group as usize].members.push(number);
        number
    }

    pub fn add_group(&mut self) -> u32 {
        self.groups.push(Group::default());
        self.groups.len() as u32 - 1
    }

    /// `upgrade` leads to `group`.
    pub fn link(&mut self, upgrade: u32, group: u32) {
        add_once(&mut self.upgrades[upgrade as usize].leads_to, group);
        add_once(&mut self.groups[group as usize].parents, upgrade);
    }

    pub fn describe(&mut self, upgrade: u32, is_known: bool, x: i32, y: i32) {
        let u = &mut self.upgrades[upgrade as usize];
        (u.is_known, u.place) = (is_known, (x, y));
    }

    pub fn is_known(&self, upgrade: u32) -> bool {
        self.at(upgrade).is_known
    }

    pub fn is_shown(&self, upgrade: u32) -> bool {
        self.at(upgrade).is_shown.get()
    }

    /// All that `item` can have
    pub fn all_of(&self, item: u32) -> &[u32] {
        &self.at(item).contains
    }

    fn at(&self, upgrade: u32) -> &Upgrade {
        &self.upgrades[upgrade as usize]
    }

    /// `Root::construct`: finds everything `item` leads to, after its groups are there.
    pub fn collect(&mut self, item: u32) {
        let mut all = Vec::new();
        self.follow(item, &mut all);
        self.upgrades[item as usize].contains = all;
    }

    fn follow(&self, upgrade: u32, all: &mut Vec<u32>) {
        for &group in &self.at(upgrade).leads_to {
            for &member in &self.groups[group as usize].members {
                if add_once(all, member) {
                    self.follow(member, all);
                }
            }
        }
    }

    /// `Upgrade::can_install`, without what its script says. `itself`: the upgrade that has the
    /// item's own name, or [`NONE`]. `loading`: a saved game only has upgrades that were known.
    pub fn can_install(&self, upgrade: u32, installed: &[u32], itself: u32, loading: bool) -> u32 {
        let has = |other: u32| {
            let is_it = |&i: &u32| self.at(i).name == self.at(other).name;
            itself != NONE && is_it(&itself) || installed.iter().any(is_it)
        };
        let has_group = |group: u32| installed.iter().any(|&i| self.at(i).group == group);

        let u = self.at(upgrade);
        if !u.is_known && !loading {
            return UNKNOWN;
        }
        if has(upgrade) {
            return INSTALLED;
        }
        let group = &self.groups[u.group as usize];
        if group.parents.iter().map(|&p| self.at(p).group).any(|g| g != NONE && !has_group(g)) {
            return PARENTS;
        }
        if group.members.iter().any(|&m| m != upgrade && has(m)) {
            return GROUP;
        }
        OK
    }

    /// `Root::get_upgrade_by_index`: which of the upgrades of `item` is at this place in the window.
    pub fn find(&self, item: u32, x: i32, y: i32) -> u32 {
        self.all_of(item).iter().copied().find(|&u| self.at(u).place == (x, y)).unwrap_or(NONE)
    }

    /// `Root::highlight_hierarchy`
    pub fn show_way(&self, item: u32, upgrade: u32) {
        for u in self.way_to(item, upgrade) {
            self.upgrades[u as usize].is_shown.set(true);
        }
    }

    /// `Root::reset_highlight`
    pub fn show_none(&self, item: u32) {
        for &u in self.all_of(item) {
            self.upgrades[u as usize].is_shown.set(false);
        }
    }

    /// `upgrade` and all that lead to it, if `item` can have it.
    fn way_to(&self, item: u32, upgrade: u32) -> Vec<u32> {
        let mut way = Vec::new();
        let name = self.at(upgrade).name;
        if let Some(&u) = self.at(item).contains.iter().find(|&&u| self.at(u).name == name) {
            self.go_back(u, &mut way);
        }
        way.sort_unstable();
        way
    }

    fn go_back(&self, upgrade: u32, way: &mut Vec<u32>) {
        if self.at(upgrade).group != NONE && add_once(way, upgrade) {
            for &parent in &self.groups[self.at(upgrade).group as usize].parents {
                self.go_back(parent, way);
            }
        }
    }
}

/// `Upgrade::get_preconditions`: what the script's answer means.
pub fn after_script(answer: i32) -> u32 {
    match answer {
        1 => MONEY,
        2 => QUEST,
        _ => OK,
    }
}

/// `shared_str`: two are the same if they point to the same text. The second is the store of all texts.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Name(pub usize, pub usize);

/// `CInventoryItem::equal_upgrades`: the same names, in any order.
pub fn are_same(a: &[Name], b: &[Name]) -> bool {
    a.len() == b.len() && a.iter().all(|name| b.iter().any(|other| other.0 == name.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An item with a first group of two, both of which lead to a second group of one.
    fn small() -> (Tree, u32, [u32; 3]) {
        let mut tree = Tree::default();
        let item = tree.add_item();
        let first = tree.add_group();
        tree.link(item, first);
        let a = tree.add_upgrade(first, NONE);
        let second = tree.add_group();
        tree.link(a, second);
        let c = tree.add_upgrade(second, NONE);
        let b = tree.add_upgrade(first, NONE);
        tree.link(b, second);
        for (i, u) in [a, b, c].into_iter().enumerate() {
            tree.describe(u, u != b, i as i32, 1);
        }
        tree.collect(item);
        (tree, item, [a, b, c])
    }

    #[test]
    fn one_after_the_other() {
        let (tree, _, [a, b, c]) = small();
        assert_eq!(tree.can_install(a, &[], NONE, false), OK);
        assert_eq!(tree.can_install(b, &[], NONE, false), UNKNOWN);
        assert_eq!(tree.can_install(b, &[], NONE, true), OK);
        assert_eq!(tree.can_install(b, &[a], NONE, true), GROUP);
        assert_eq!(tree.can_install(c, &[], NONE, false), PARENTS);
        assert_eq!(tree.can_install(c, &[a], NONE, false), OK);
        assert_eq!(tree.can_install(c, &[a, c], NONE, false), INSTALLED);
    }

    #[test]
    fn the_window() {
        let (tree, item, [a, b, c]) = small();
        assert_eq!(tree.at(item).contains, [a, c, b]);
        assert_eq!((tree.find(item, 2, 1), tree.find(item, 2, 2)), (c, NONE));
        assert_eq!(tree.way_to(item, c), [a, c, b]);
        assert_eq!(tree.way_to(item, b), [b]);
        let mut tree = tree;
        tree.show_way(item, b);
        assert_eq!([a, b, c].map(|u| tree.is_shown(u)), [false, true, false]);
        tree.show_none(item);
        assert!(!tree.is_shown(b));
    }

    #[test]
    fn sets() {
        let [a, b, c] = [1, 2, 3].map(|n| Name(n, 9));
        assert!(are_same(&[a, b], &[b, a]) && !are_same(&[a], &[a, b]) && !are_same(&[a, c], &[a, b]));
        assert_eq!((after_script(0), after_script(1), after_script(2), after_script(7)), (OK, MONEY, QUEST, OK));
    }
}
