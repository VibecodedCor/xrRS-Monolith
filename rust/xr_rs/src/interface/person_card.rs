//! Who somebody is: a picture, the name, rank, community, reputation, relation to the player and perhaps a biography.
//! `CUICharacterInfo`, which is gone. The menu shows two of them.
//!
//! The relation can change while it is shown, so it is asked for now and then.

#![allow(clippy::missing_safety_doc)]

use super::own::{self, Base, Own};
use super::page::{clock, said, Control, Kind, Layout};
use super::pda::{is_relation_due, relation_color};
use super::pda_ffi::{name_of, NamesOf};
use super::shared::{OnceCell, Rc};
use super::xml::Node;
use crate::alife;
use crate::creatures;
use crate::entities::cast::{stands, Person};
use crate::entities::fields::{ALifeCreatureAbstractFields, ALifeTraderAbstractFields, Entity};
use crate::entities::kinds::Kind as Entities;
use crate::rules::relations::{self, xr_rs_people_name, By};
use crate::math::color::argb;
use crate::math::Vec2;
use core::cell::Cell;
use core::ffi::CStr;
use std::ffi::CString;


/// Nobody has this id
const NOBODY: u16 = u16::MAX;

/// What is on the card, from the back to the front, with their elements in the layout file. Any of them can be missing.
const PARTS: [&CStr; 12] = [
    c"icon",
    c"icon_over",
    c"name_caption",
    c"name_static",
    c"rank_caption",
    c"rank_static",
    c"community_caption",
    c"community_static",
    c"reputation_caption",
    c"reputation_static",
    c"relation_caption",
    c"relation_static",
];
const PICTURE: usize = 0;
const FRAME: usize = 1;
const RELATION_TITLE: usize = 10;
const RELATION: usize = 11;
/// The name, rank, community and reputation, and the relation
const VALUES: [usize; 5] = [3, 5, 7, 9, RELATION];

struct Built {
    window: Control,
    parts: [Option<Control>; PARTS.len()],
    biography: Option<Control>,
}

/// `XrRsPersonCard`
pub struct Card {
    id: Cell<u16>,
    /// The relation is not shown yet.
    is_new: Cell<bool>,
    built: OnceCell<Built>,
}

impl Card {
    unsafe fn build(this: &Rc<Card>, parent: Control, layout: &Layout, path: &CStr) {
        let window = own::window(Kind::Window, this.clone()).to_parent();
        parent.attach(window);
        let element = layout.element(path);
        window.place(Vec2::new(element.float(c"x", 0.0), element.float(c"y", 0.0)));
        window.resize(Vec2::new(element.float(c"width", 0.0), element.float(c"height", 0.0)));
        let built = layout.within(element, || {
            let parts = PARTS.map(|name| Control::if_there(layout, name, Kind::Static, window));
            if let Some(picture) = parts[PICTURE] {
                picture.cover_with_picture();
            }
            for part in [PICTURE, FRAME] {
                if let Some(c) = parts[part] {
                    c.show(true);
                    c.enable(true);
                }
            }
            Built { window, parts, biography: Control::if_there(layout, c"biography_list", Kind::List, window) }
        });
        let _ = this.built.set(built);
    }

    fn part(&self, part: usize) -> Option<Control> {
        self.built.get().and_then(|b| b.parts[part])
    }
    unsafe fn show_parts(&self, shown: bool) {
        for c in self.built.get().iter().flat_map(|b| b.parts).flatten() {
            c.show(shown);
        }
    }

    /// It is about whoever has this number.
    pub unsafe fn set(&self, id: u16) {
        let entity = somebody(id).expect("the one on the card is not there");
        let person = Person::of(entity);
        let character = person.character();
        self.id.set(id);
        let name = said(entity.of::<ALifeTraderAbstractFields>().shown_name.c_text());
        let rank = name_of(NamesOf::Ranks, person.rank());
        let community = said(xr_rs_people_name(By::Community, person.community()));
        let reputation = name_of(NamesOf::Reputations, person.reputation());
        for (part, name) in VALUES.into_iter().zip([name, rank, community, reputation]) {
            if let Some(c) = self.part(part) {
                c.named_text(name);
            }
        }
        if let Some(list) = self.built.get().and_then(|b| b.biography).filter(|list| list.face().is_enabled()) {
            list.list_clear();
            let text = said(character.bio.c_text());
            if !text.is_empty() {
                let c = Control::alone(Kind::Text);
                c.set_width(list.list_child_width());
                c.text(text);
                c.grow_to_text();
                list.list_add(c);
            }
        }
        self.is_new.set(true);
        self.show_parts(true);
        if let Some(picture) = self.part(PICTURE) {
            picture.picture(said(character.icon.c_text()));
        }
    }

    /// It is about nobody.
    pub unsafe fn clear(&self) {
        for c in VALUES.into_iter().filter_map(|part| self.part(part)) {
            c.text(c"");
        }
        self.show_parts(false);
    }

    unsafe fn show_relation(&self, id: u16) {
        let (Some(relation), Some(title)) = (self.part(RELATION), self.part(RELATION_TITLE)) else { return };
        let is_other = creatures::actor().id() != id;
        title.show(is_other);
        relation.show(is_other);
        if is_other {
            let [of, to] = [id, creatures::actor().id()].map(|id| stands(somebody(id).expect("the one on the card is not there")));
            relation.text_color(relation_color(relations::relation(&of, &to)));
            relation.named_text(name_of(NamesOf::Goodwills, relations::attitude(&of, &to)));
        }
    }
}

impl Own for Card {
    unsafe fn update(&self, base: Base) {
        base.update();
        let id = self.id.get();
        if id == NOBODY || !is_relation_due(self.is_new.get(), clock().frame) {
            return;
        }
        self.is_new.set(false);
        let Some(entity) = somebody(id) else {
            self.id.set(NOBODY);
            return;
        };
        self.show_relation(id);
        if let Some(picture) = self.part(PICTURE) {
            if entity.is(Entities::ALifeCreatureAbstract) && !(entity.of::<ALifeCreatureAbstractFields>().health > 0.0) {
                picture.tint(argb(255, 255, 160, 160));
            }
        }
    }
}

/// Makes it as an element of a layout file has it, in `parent`, which deletes it. The result lives as long as that window.
impl Card {
    /// In `parent`, which deletes it
    pub unsafe fn new(parent: Control, layout: &Layout, path: &CStr) -> Rc<Card> {
        let card = Rc::new(Card { id: Cell::new(NOBODY), is_new: Cell::new(false), built: OnceCell::new() });
        Card::build(&card, parent, layout, path);
        card
    }
    pub unsafe fn show(&self, shown: bool) {
        if let Some(b) = self.built.get() {
            b.window.show(shown);
        }
    }
}

/// The server object of somebody who can be on a card
unsafe fn somebody<'a>(id: u16) -> Option<Entity<'a>> {
    let life = alife::game::life().as_ref()?;
    life.entity(id).filter(|entity| entity.is(Entities::ALifeTraderAbstract))
}

/// The picture of the one with this number
pub unsafe fn picture_of(id: u16) -> CString {
    let person = Person::of(somebody(id).expect("somebody without a picture"));
    said(person.character().icon.c_text()).to_owned()
}
