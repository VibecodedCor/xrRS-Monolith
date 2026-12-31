//! Reads who people can be from the XML files of the game: characters with their looks, supplies and dialogs, and the profiles
//! that say which of them fit. From `specific_character.cpp` and `character_info.cpp` in `src/xrServerEntities`. Which character
//! somebody gets is in [`super::cast`].
//!
//! Original code (c) GSC Game World, used under the terms in `License.txt` (keep the notice, no commercial use).

use super::fields::set_text;
use crate::configs::{shared, Config, SharedStr};
use crate::crash;
use crate::math::random::Shared;
use crate::rules::relations::{By, People};
use crate::text_and_console::xml_tree::Node;
use core::ffi::CStr;
use core::mem::offset_of;
use core::ptr::null;
use std::ffi::CString;

/// `NO_RANK` and `NO_REPUTATION`
pub const NO_LEVEL: i32 = -i32::MAX;
pub const NO_COMMUNITY: i32 = -1;

/// Who somebody can be, and everybody who is it. C++ sees the first ones, `CSpecificCharacter`.
#[repr(C)]
pub struct Character {
    pub voice: SharedStr,
    pub wound_weights: SharedStr,
    pub terrain: SharedStr,
    pub icon: SharedStr,
    pub panic_threshold: f32,
    pub hit_probability: f32,
    pub crouch_type: i32,
    pub is_money_endless: bool,
    // ---- from here on for Rust alone ----
    pub is_mechanic: bool,
    pub is_not_by_chance: bool,
    pub is_by_default: bool,
    /// Nothing of him is missing any more: scripts have had their say.
    pub is_read: bool,
    pub community: i32,
    /// Rank and reputation, at least and at most
    pub levels: [[i32; 2]; 2],
    pub money: [u32; 2],
    pub name: SharedStr,
    pub bio: SharedStr,
    /// What he has from the start, as a config, and that config once it was needed
    pub supplies: SharedStr,
    pub supplies_read: Option<Box<Config>>,
    pub config: SharedStr,
    pub visual: SharedStr,
    pub start_dialog: SharedStr,
    /// What the player can say to him alone
    pub dialogs: Vec<SharedStr>,
    pub classes: Vec<SharedStr>,
}

const _: () = assert!(offset_of!(Character, panic_threshold) == 64 && offset_of!(Character, is_money_endless) == 76);

/// `SCharacterProfile`
pub struct Profile {
    /// Nobody else fits, if there is one.
    pub character: SharedStr,
    pub class: SharedStr,
    /// Rank and reputation
    pub levels: [i32; 2],
}

fn set(text: &mut SharedStr, to: Option<&CStr>) {
    set_text(text, to.map_or(null(), CStr::as_ptr));
}

fn stop(why: &str, id: &CStr) -> ! {
    crash::failed("", why, &[id.to_bytes()])
}
pub fn unknown_community(community: &CStr, id: &CStr) -> ! {
    crash::fatal([b"wrong 'community' '", community.to_bytes(), b"' in specific character ", id.to_bytes(), b" "].concat())
}

const LEVELS: [(&CStr, &str); 2] = [
    (c"rank", "'rank' field not fulfiled for specific character"),
    (c"reputation", "'reputation' field not fulfiled for specific character"),
];

/// A limit that is the number for "none" is none.
fn limits(node: &Node, name: &CStr) -> Option<[i32; 2]> {
    let level = node.child(name)?;
    let read = |limit| level.int_attribute(limit).filter(|&n| n != NO_LEVEL);
    Some([read(c"min")?, read(c"max")?])
}

fn lower(text: &CStr) -> CString {
    CString::new(text.to_bytes().to_ascii_lowercase()).unwrap_or_default()
}

/// `\n` in a file is a new line.
fn with_breaks(text: &[u8]) -> CString {
    let mut result = Vec::with_capacity(text.len());
    for &c in text {
        match result.last_mut() {
            Some(last @ b'\\') if c == b'n' => *last = b'\n',
            _ => result.push(c),
        }
    }
    CString::new(result).unwrap_or_default()
}

impl Character {
    pub fn empty() -> Character {
        const NO: SharedStr = SharedStr::NULL;
        Character {
            voice: NO,
            wound_weights: NO,
            terrain: NO,
            icon: NO,
            panic_threshold: 0.0,
            hit_probability: 1.0,
            crouch_type: 0,
            is_money_endless: false,
            is_mechanic: false,
            is_not_by_chance: false,
            is_by_default: false,
            is_read: false,
            community: NO_COMMUNITY,
            levels: [[NO_LEVEL; 2]; 2],
            money: [0; 2],
            name: NO,
            bio: NO,
            supplies: NO,
            supplies_read: None,
            config: NO,
            visual: NO,
            start_dialog: NO,
            dialogs: Vec::new(),
            classes: Vec::new(),
        }
    }

    /// What scripts are asked about first
    pub fn read_dialogs(&mut self, node: &Node, id: &CStr) {
        let is = |name| node.int_attribute(name) == Some(1);
        // A script may have stopped it last time.
        self.dialogs.clear();
        self.classes.clear();
        self.is_not_by_chance = is(c"no_random");
        self.is_by_default = is(c"team_default");
        if self.is_not_by_chance && self.is_by_default {
            stop("cannot set 'no_random' and 'team_default' flags simultaneously, profile id", id);
        }
        set(&mut self.start_dialog, node.text(c"start_dialog"));
        for dialog in node.children(c"actor_dialog") {
            self.dialogs.push(shared(dialog.words().unwrap_or_default().to_bytes()));
        }
    }

    pub fn read(&mut self, node: &Node, id: &CStr, people: &People) {
        let text = |name| node.text(name).unwrap_or(c"");
        set(&mut self.icon, node.text(c"icon").or(Some(c"ui_npc_u_barman")));
        set(&mut self.wound_weights, node.text(c"critical_wound_weights").or(Some(c"1")));
        set(&mut self.supplies, Some(&with_breaks(text(c"supplies").to_bytes())));
        for (field, name) in [
            (&mut self.name, c"name"),
            (&mut self.bio, c"bio"),
            (&mut self.visual, c"visual"),
            (&mut self.config, c"npc_config"),
            (&mut self.voice, c"snd_config"),
            (&mut self.terrain, c"terrain_sect"),
        ] {
            set(field, Some(text(name)));
        }
        self.panic_threshold = node.float(c"panic_threshold").unwrap_or(0.0);
        self.hit_probability = node.float(c"hit_probability_factor").unwrap_or(1.0);
        self.crouch_type = node.int(c"crouch_type").unwrap_or(0);
        self.is_mechanic = node.int(c"mechanic_mode") == Some(1);

        // As many as there are, but the engine has always taken the first one for all of them.
        let class = lower(text(c"class"));
        for _ in node.children(c"class") {
            self.classes.push(shared(class.to_bytes()));
        }

        let Some(community) = node.text(c"community") else { stop("'community' field not fulfiled for specific character", id) };
        self.community = people.find(By::Community, &lower(community)).unwrap_or_else(|| unknown_community(community, id));
        for (own, (name, trouble)) in self.levels.iter_mut().zip(LEVELS) {
            let Some(both) = limits(node, name).or_else(|| node.int(name).filter(|&n| n != NO_LEVEL).map(|n| [n; 2])) else {
                stop(trouble, id);
            };
            *own = both;
            own.sort_unstable();
        }
        let money = |name| node.child(c"money").and_then(|m| m.int_attribute(name)).unwrap_or(0);
        self.money = [money(c"min") as u32, money(c"max") as u32];
        self.money[1] = self.money[1].max(self.money[0]);
        self.is_money_endless = money(c"infinitive") != 0;
    }

    /// Scripts have put other values there.
    pub fn tidy(&mut self) {
        let supplies = with_breaks(self.supplies.text());
        set(&mut self.supplies, Some(&supplies));
        for level in &mut self.levels {
            level.sort_unstable();
        }
        self.money.sort_unstable_by_key(|&m| m as i32);
    }
}

impl Profile {
    pub fn empty() -> Profile {
        Profile { character: SharedStr::NULL, class: SharedStr::NULL, levels: [NO_LEVEL; 2] }
    }

    pub fn read(&mut self, node: &Node, random: &Shared) {
        let character = node.text(c"specific_character");
        set(&mut self.character, character);
        if character.is_some() {
            return;
        }
        set(&mut self.class, node.text(c"class").map(lower).as_deref());
        self.levels = [c"rank", c"reputation"].map(|name| match limits(node, name) {
            Some([lowest, highest]) if lowest < highest => random.rand_i_range(lowest, highest),
            // the wrong way round only the lower one counts
            Some([_, highest]) => highest,
            None => node.int(name).unwrap_or(NO_LEVEL),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breaks_lines() {
        for (text, broken) in [("", ""), ("\\n", "\n"), ("a\\\\nb", "a\\\nb"), ("\\n\\n\\", "\n\n\\"), ("n\\", "n\\"), ("\n", "\n")] {
            assert_eq!(with_breaks(text.as_bytes()).to_str(), Ok(broken));
        }
    }
}
