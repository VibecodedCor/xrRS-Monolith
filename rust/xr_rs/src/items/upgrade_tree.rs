//! All upgrades of all items, as the configs have them. What is done with them is in [`super::upgrades`], which one an item may get in
//! [`crate::gear::upgrades`].

use crate::game_sound::{item, item_count};
use crate::gear::upgrades::{Tree, NONE};
use crate::mutants::settings::if_there;
use crate::num;
use crate::weather_config::Section;
use core::ffi::CStr;
use std::collections::HashMap;
use std::ffi::CString;

/// `max_properties_count`
pub const PROPERTIES: usize = 4;

/// What is written of an upgrade. Each script is the name of a function and what it is told.
pub struct Texts {
    pub id: CString,
    /// What it changes in the item
    pub section: CString,
    pub name: CString,
    pub description: CString,
    pub icon: CString,
    pub precondition: [CString; 2],
    pub effect: [CString; 2],
    pub prerequisite: [CString; 2],
    pub properties: [Option<CString>; PROPERTIES],
}

/// Something with upgrades
pub struct Item {
    pub number: u32,
    /// The window for it
    pub scheme: CString,
    /// What it has from the start
    pub installed: Vec<CString>,
}

#[derive(Default)]
pub struct Upgrades {
    pub tree: Tree,
    /// The last one with that name
    by_name: HashMap<CString, u32>,
    groups: HashMap<CString, u32>,
    pub items: HashMap<CString, Item>,
    /// Each upgrade before those that it leads to, with its number
    pub read: Vec<(u32, Texts)>,
}

/// The parts of a list, as `_GetItem` finds them
fn list(text: &CStr) -> Vec<CString> {
    let bytes = text.to_bytes();
    (0..item_count(bytes)).map(|i| CString::new(item(bytes, i, bytes.len() + 1)).unwrap_or_default()).collect()
}

impl Upgrades {
    pub fn by_name(&self, name: &CStr) -> u32 {
        self.by_name.get(name).copied().unwrap_or(NONE)
    }

    /// `load_all_inventory` for one section, which need not have upgrades
    pub fn add_item(&mut self, from: &Section) {
        let text = |key| from.ask_text(key, false).filter(|text| !text.is_empty());
        let (Some(groups), Some(scheme)) = (text(c"upgrades"), text(c"upgrade_scheme")) else { return };
        let number = self.tree.add_item();
        self.lead_to(number, groups, from);
        self.tree.collect(number);
        let installed = text(c"installed_upgrades").map_or(Vec::new(), list);
        self.items.insert(from.name().into(), Item { number, scheme: scheme.into(), installed });
    }

    /// `add_dependent_groups`
    fn lead_to(&mut self, upgrade: u32, groups: &CStr, from: &Section) {
        for name in list(groups) {
            if let Some(&group) = self.groups.get(&name) {
                self.tree.link(upgrade, group);
                continue;
            }
            let group = self.tree.add_group();
            self.tree.link(upgrade, group);
            let members = from.other(&name).ask_text(c"elements", true).map_or(Vec::new(), list);
            self.groups.insert(name, group);
            for member in members {
                self.add_upgrade(&from.other(&member), group);
            }
        }
    }

    /// `Upgrade::construct`
    fn add_upgrade(&mut self, from: &Section, group: u32) {
        let number = self.tree.add_upgrade(group, self.by_name(from.name()));
        self.by_name.insert(from.name().into(), number);

        let properties = from.ask_text(c"property", true).unwrap_or_default().to_bytes();
        let text = |key| from.ask_text(key, true).unwrap_or_default().to_owned();
        let texts = Texts {
            id: from.name().into(),
            section: text(c"section"),
            name: text(c"name"),
            description: text(c"description"),
            icon: text(c"icon"),
            precondition: [text(c"precondition_functor"), text(c"precondition_parameter")],
            effect: [text(c"effect_functor"), text(c"effect_parameter")],
            prerequisite: [text(c"prereq_functor"), text(c"prereq_params")],
            properties: core::array::from_fn(|i| CString::new(item(properties, i, 256)).ok().filter(|name| !name.is_empty())),
        };
        self.read.push((number, texts));

        self.lead_to(number, from.ask_text(c"effects", true).unwrap_or_default(), from);
        let mut place = [0; 2];
        num::scan_ints(from.ask_text(c"scheme_index", true).unwrap_or_default().to_bytes(), &mut place);
        self.tree.describe(number, if_there(from, c"known").unwrap_or(false), place[0], place[1]);
    }
}
