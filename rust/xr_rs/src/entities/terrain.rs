//! Which places of the game's map somebody may go to: `setup_location_types*` of `xrServer_Objects_ALife_Monsters.cpp` in
//! `src/xrServerEntities`. A place has four numbers, and a mask says which of them fit, 255 for any.
//!
//! Original code (c) GSC Game World, used under the terms in `License.txt` (keep the notice, no commercial use).

use super::fields::{List, ShortList, Terrain};
use crate::configs::{Config, Sect};
use crate::ltx::{get_item, get_item_count};
use crate::num::atoi;

const NUMBERS: usize = 4;
const ANYWHERE: Terrain = Terrain(ShortList::full([255; NUMBERS]));

/// As many whole masks as there are in a list with commas
fn numbers(text: &[u8]) -> impl Iterator<Item = [u8; NUMBERS]> + '_ {
    let number = |at| atoi(get_item(text, at, b',', usize::MAX).unwrap_or_default()) as u8;
    (0..get_item_count(text, b',') / NUMBERS).map(move |mask| core::array::from_fn(|i| number(mask * NUMBERS + i)))
}
fn masks(text: &[u8]) -> impl Iterator<Item = Terrain> + '_ {
    numbers(text).map(|mask| Terrain(ShortList::full(mask)))
}

/// Where an object may go: what `own`, its config from the level, says, or else its section of the game's settings
pub(crate) fn of(section: &[u8], own: Option<&Config>) -> Vec<[u8; NUMBERS]> {
    match own.and_then(|own| Some((own, told(own, b"alife")?))) {
        Some((own, text)) => in_config(own, text),
        None => {
            let settings = crate::things::settings();
            in_config(settings, told(settings, section).unwrap_or(section))
        }
    }
}

/// What [`read`] finds
fn in_config(config: &Config, text: &[u8]) -> Vec<[u8; NUMBERS]> {
    let mut found: Vec<_> = match config.section(text) {
        Some(section) => {
            let lines = section.lines().iter().map(|line| line.first.text());
            lines.filter(|line| get_item_count(line, b',') == NUMBERS).flat_map(numbers).collect()
        }
        None => numbers(text).collect(),
    };
    if found.is_empty() {
        found.push([255; NUMBERS]);
    }
    found
}

/// Where they are kept: by C++ or here
pub trait Masks {
    fn has_none(&self) -> bool;
    fn begin(&mut self);
    fn add(&mut self, more: &[Terrain]);
}
impl Masks for List<Terrain> {
    fn has_none(&self) -> bool {
        self.all().is_empty()
    }
    fn begin(&mut self) {
        self.resize(0);
    }
    fn add(&mut self, more: &[Terrain]) {
        let count = self.all().len();
        self.resize(count + more.len())[count..].copy_from_slice(more);
    }
}
impl Masks for Vec<Terrain> {
    fn has_none(&self) -> bool {
        self.is_empty()
    }
    fn begin(&mut self) {
        self.clear();
    }
    fn add(&mut self, more: &[Terrain]) {
        self.extend_from_slice(more);
    }
}

/// Each line with four numbers is a mask.
pub fn add_section(list: &mut impl Masks, section: &Sect) {
    let lines = section.lines().iter().map(|line| line.first.text());
    let mut more: Vec<_> = lines.filter(|line| get_item_count(line, b',') == NUMBERS).flat_map(masks).collect();
    if more.is_empty() && list.has_none() {
        more.push(ANYWHERE);
    }
    list.add(&more);
}

pub fn add_line(list: &mut impl Masks, line: &[u8]) {
    let mut more: Vec<_> = masks(line).collect();
    if more.is_empty() {
        more.push(ANYWHERE);
    }
    list.add(&more);
}

/// `text`: the section of `config` with the masks, or the masks themselves
pub fn read(list: &mut impl Masks, config: &Config, text: &[u8]) {
    list.begin();
    match config.section(text) {
        Some(section) => add_section(list, section),
        None => add_line(list, text),
    }
}

/// What `config` says of it in `section`
fn told<'a>(config: &'a Config, section: &[u8]) -> Option<&'a [u8]> {
    config.section(section)?.line(b"terrain").map(|line| line.second.text())
}

/// `CLocationManager::Load`: the masks that `section` names, or those in it
pub fn load(list: &mut impl Masks, config: &Config, section: &[u8]) {
    read(list, config, told(config, section).unwrap_or(section));
}

/// `CLocationManager::reload`: `own` is what it has got when it was made, and need not say anything.
pub fn load_own(list: &mut impl Masks, own: &Config) {
    if let Some(text) = told(own, b"alife") {
        read(list, own, text);
    }
}

// ---- C interface, declared in src/xrGame/location_manager.h and src/xrServerEntities ----

