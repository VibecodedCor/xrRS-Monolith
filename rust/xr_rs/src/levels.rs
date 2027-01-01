//! What the classes of an object do of a [`Deed`], each in its place: something of the level, something with a body, somebody who can die,
//! something to carry. A thing's own [`Whole`](crate::whole::Whole) comes first and asks for these with [`Me::usual`](crate::whole::Me::usual).
//!
//! How it works, and how a virtual function of C++ goes over to it:
//!
//! 1. Every object is made with a [`Kind`]. [`Kind::level`] says from which classes it is made: a class signs up there, and with a line in
//!    [`xr_rs_whole_class`].
//! 2. [`Object::is_told`] is what the call of a virtual function was: the [`Whole`](crate::whole::Whole) of the object, if it
//!    [wants](crate::whole::Whole::WANTS) that deed, or else [`usual`]. C++ that is still there calls `xr_rs_whole_is_told`. Call these
//!    from Rust, and not a door into C++ that calls the virtual function.
//! 3. [`usual`] has one function for each deed, and in it the classes in their old order. Something that only one class does belongs into
//!    the file of that class, with one line here.
//! 4. A virtual function that is no deed, most of all one that only answers something, becomes a function of [`Object`] in the file of the
//!    class that has it first. It asks [`Kind::level`], or [`Object::whole`] for one with something of its own. See [`Object::is_useful`].
//! 5. Then its door goes (a line in one of the `act` functions of C++), then the function in the C++ classes. A class that only has its
//!    casts left keeps those until objects are made in Rust.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::common_npc::{self as npcs, Npc};
use crate::engine_core::streams;
use crate::game_object::{self as plain, body, life};
use crate::game_server::events::ev;
use crate::gear::wearer::Wearer;
use crate::graphics::hands as models;
use crate::graphics::scene::{xr_rs_scene_add, Scene};
use crate::hit::Blow;
use crate::math::Vec3;
use crate::items::explosion;
use crate::items::explosive::{self, Explosion};
use crate::items::item::{self, Item};
use crate::items::owner::{self, Owner};
use crate::items::{missile, rocket};
use crate::object::{Kind as Part, Object};
use crate::physics::hands as bodies;
use crate::physics::walker;
use crate::ragdoll::support;
use crate::rules::ffi::exports;
use crate::scripts::ordered::{self, Ordered};
use crate::shader_bus_ffi::{self as bus, xr_rs_sb_masks_live};
use crate::solids;
use crate::things::bits;
use crate::whole::{config, xr_rs_whole_class, find, Deed, Kind, What};
use core::ffi::{c_void, CStr};
use core::ptr::null_mut;

const FULL: &str = "NET_Packet overflow: write exceeds 16 KB packet limit";
/// `STYPE_COLLIDEABLE`, `STYPE_SHAPE`
const IN_THE_WAY: u32 = 1 << 2 | 1 << 7;

/// What a class is made from
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Level {
    /// Only something of the level
    Plain,
    /// The same, an anomaly
    Zone,
    /// It has a body.
    Solid,
    /// It can die: a crow, a phantom.
    Entity,
    /// A trader
    Person,
    Player,
    /// Mutants and stalkers
    Creature,
    /// A creature that can be carried
    Rat,
    /// Something to carry
    Item,
    Rocket,
    Car,
    Helicopter,
    /// Something that only scripts move
    Scripted,
}

impl Kind {
    pub(crate) fn level(self) -> Level {
        use Kind::*;
        match self {
            Chest | WayOut | Restrictor | ScriptZone | SmartZone | SmartCover => Level::Plain,
            Zone | Mincer | Mosquito | Torrid | Campfire | Ameba | Hairs | Radioactive | NoGravity => Level::Zone,
            Lamp | Projector | Debris | Loose | Destroyable | Pane | Ladder | Seat | Stand => Level::Solid,
            Crow | Phantom => Level::Entity,
            Trader => Level::Person,
            Player => Level::Player,
            Bloodsucker | Boar | Burer | Cat | Chimera | Controller | Dog | Flesh | Fracture | Giant | Poltergeist | Pseudodog | PsyDog
            | PsyDogPhantom | Snork | Tushkano | Zombie | Stalker => Level::Creature,
            Rat => Level::Rat,
            Rocket => Level::Rocket,
            Car => Level::Car,
            Helicopter => Level::Helicopter,
            Scripted => Level::Scripted,
            _ => Level::Item,
        }
    }
}

impl Level {
    pub(crate) fn is_plain(self) -> bool {
        matches!(self, Level::Plain | Level::Zone | Level::Scripted)
    }
    /// `CEntity`
    pub(crate) fn can_die(self) -> bool {
        matches!(self, Level::Entity | Level::Car | Level::Helicopter) || self.is_alive()
    }
    /// `CEntityAlive`
    pub(crate) fn is_alive(self) -> bool {
        matches!(self, Level::Person | Level::Player) || self.is_npc()
    }
    /// `CCustomMonster`
    pub(crate) fn is_npc(self) -> bool {
        matches!(self, Level::Creature | Level::Rat)
    }
    fn owns(self) -> bool {
        matches!(self, Level::Person | Level::Player)
    }
    /// `CPhysicItem`
    pub(crate) fn is_carried(self) -> bool {
        matches!(self, Level::Item | Level::Rocket)
    }
    fn explodes(self) -> bool {
        matches!(self, Level::Car | Level::Helicopter)
    }
}

unsafe fn npc(it: Object) -> &'static Npc {
    Npc::of(it).expect("a creature")
}
unsafe fn item(it: Object) -> *mut Item {
    Item::of(it).expect("something to carry")
}
unsafe fn owner(it: Object) -> *mut Owner {
    Owner::of(it).expect("somebody who has things")
}
unsafe fn orders(it: Object) -> &'static Ordered {
    Ordered::of(it).expect("somebody whom scripts can give orders to")
}
unsafe fn blast(it: Object) -> *mut Explosion {
    explosive::of(it).expect("something that explodes")
}
unsafe fn item_does(it: Object, what: item::Deed, with: *mut c_void) {
    Item::does(item(it), what, with);
}

/// `ProcessScripts`, if a script leads it
pub(crate) unsafe fn obeys(it: Object) {
    orders(it).obeys();
}
pub(crate) unsafe fn obeys_if_led(it: Object) {
    if orders(it).has_control() {
        obeys(it);
    }
}

/// `setup_physic_shell`: it gets a body where it lies.
pub(crate) unsafe fn lies_down(it: Object, kind: Kind) {
    match kind.level() {
        Level::Rat => {} // It gets its body when it dies.
        _ if kind.is_for_hands() => _ = it.does(What::GetsBody, 0, null_mut::<c_void>()),
        Level::Item if kind != Kind::Torch => body::item_is_laid(it),
        Level::Rocket => body::item_is_laid(it),
        _ => solids::xr_rs_solid_lay(it.solid()),
    }
}

/// `activate_physic_shell`: it gets a body and flies or falls.
pub(crate) unsafe fn is_thrown(it: Object, kind: Kind) {
    let gets_body = || item_does(it, item::Deed::GetBody, null_mut());
    match kind {
        Kind::Rat => gets_body(),
        Kind::Rocket => (*it.whole::<rocket::Rocket>().expect("a rocket")).fly_as_launched(),
        Kind::Gun => falls_in_front(it),
        Kind::Bolt | Kind::Grenade => {
            let missile = it.whole::<missile::Missile>().expect("something to throw");
            if !missile::Missile::flies(missile) {
                gets_body();
            }
            missile::Missile::is_loose(missile);
        }
        Kind::Torch => solids::xr_rs_solid_throw(it.solid()),
        _ if kind.level() == Level::Item => gets_body(),
        _ => solids::xr_rs_solid_throw(it.solid()),
    }
}

/// A weapon falls from where it is seen, or in front of the player.
unsafe fn falls_in_front(it: Object) {
    it.does(What::FollowsHands, 0, null_mut::<c_void>());
    if let Some(player) = it.parent().filter(|holder| holder.is(Part::Actor)) {
        let look = Item::look_of(player);
        let ahead = Vec3::new(look.x, 0.0, look.z).normalize_safe();
        let at = player.position();
        it.set_position(Vec3::new(at.x, it.position().y, at.z) + ahead * 0.3);
    }
    solids::xr_rs_solid_throw(it.solid());
}

/// `on_activate_physic_shell`: what [`is_thrown`] does if nothing holds it in its hands
pub(crate) unsafe fn is_let_fall(it: Object, kind: Kind) {
    match kind.level() {
        Level::Rat => {
            it.set_place(it.parent().expect("somebody has it").place());
            solids::xr_rs_solid_throw(it.solid());
        }
        Level::Rocket => is_thrown(it, kind),
        _ => body::item_is_thrown(it),
    }
}

/// A [`Deed`] as the classes before its own do it. False only if it does not come, if a question is answered so, or if none of them knows it
///
/// # Safety
/// As for [`Object::deed`]
pub(crate) unsafe fn usual(it: Object, kind: Kind, deed: Deed) -> bool {
    let level = kind.level();
    let with = deed.with();
    if level.is_npc() {
        if let Some(done) = npc(it).does(deed) {
            if done && level == Level::Rat {
                rat_does_as_item(it, deed);
            }
            return done;
        }
    }
    match deed.what {
        What::Comes => return comes(it, kind, level, with),
        What::Goes => goes(it, level),
        What::Frame => has_frame(it, level),
        What::Think => thinks(it, level, deed.which),
        What::Save => saves(it, level, deed),
        What::Load => loads(it, level, with),
        What::SaveState => {
            life::xr_rs_object_saves(it, deed.packet());
            if level == Level::Player {
                support::xr_rs_support_saves(support::of(it), deed.packet());
            }
        }
        What::Event => happens(it, level, deed),
        What::Hit => is_hit(it, level, with.cast()),
        What::Reads => reads(it, level, deed.text()),
        What::ReadsAgain => reads_again(it, level, deed.text()),
        What::BeginsAgain => begins_again(it, level),
        What::Forgets => forgets(it, level, with),
        What::LookChanged => looks_else(it, level),
        What::Moves => life::xr_rs_object_moves(it),
        What::Drawn => {
            life::xr_rs_object_is_drawn(it, with.cast());
            if level == Level::Item {
                is_drawn_as_item(it, with.cast());
            }
        }
        What::BeforeTaken => {
            if level == Level::Rat {
                it.show(false);
                it.enable(false);
                if let Some(shell) = it.body() {
                    bodies::leave_world(shell);
                }
            } else {
                it.show(false);
                if level.is_carried() {
                    body::item_is_shown(it, false);
                    solids::scale_held(it.solid(), true);
                }
            }
        }
        What::AfterTaken => {
            if matches!(level, Level::Item | Level::Rat) {
                item_does(it, item::Deed::IsTaken, null_mut());
            }
        }
        What::BeforeLetGo => is_let_go(it, kind, level, deed.which != 0),
        What::AfterLetGo => is_free(it, level),
        What::Dies => match level {
            _ if level.can_die() => it.as_living().dies(Object::new(with)),
            _ => {}
        },

        What::Useful => {
            return it.can_be_taken(kind);
        }
        What::CanTake => return (*item(it)).may_be_taken(),
        What::Tells => {
            if level != Level::Rocket {
                deed.packet().w_u8(0).expect(FULL); // How it lies was only sent to other computers.
            }
        }
        What::Upgraded => return Item::upgrade(item(it), with.cast(), deed.which != 0),
        What::GetsBody => body::item_is_laid(it),
        What::Pushed => body::xr_rs_solid_is_pushed(it, with.cast()),
        What::ToSlot | What::ToBag => {}
        _ => return false,
    }
    true
}

/// A rat can be carried once it is dead: `CEatableItem`, after what it does as an NPC
unsafe fn rat_does_as_item(it: Object, deed: Deed) {
    let what = match deed.what {
        What::Reads => item::Deed::Read,
        What::ReadsAgain => item::Deed::ReadAgain,
        What::BeginsAgain => item::Deed::BeginAgain,
        What::Comes => item::Deed::Come,
        _ => return,
    };
    item_does(it, what, deed.with());
}

unsafe fn comes(it: Object, kind: Kind, level: Level, record: *mut c_void) -> bool {
    match level {
        Level::Plain | Level::Zone => plain::comes(it, record),
        Level::Scripted => plain::comes(it, record) && is_here(it),
        Level::Solid => body::comes(it, record),
        Level::Entity | Level::Car | Level::Helicopter => it.as_living().comes(record),
        Level::Player => owner::xr_rs_owner_comes(owner(it), it, record) && it.as_living().comes(record),
        Level::Person => owner::xr_rs_owner_comes(owner(it), it, record) && it.as_living().comes(record) && is_here(it),
        Level::Creature | Level::Rat => unreachable!("NPCs do this in their own way"),
        Level::Item | Level::Rocket => {
            let comes = body::item_comes(it, record);
            if comes {
                if (*crate::entities::fields::Entity::new(record.cast()).address()).id_parent == u16::MAX && it.body().is_none() {
                    lies_down(it, kind);
                }
                body::item_is_shown(it, true);
            }
            if comes || level == Level::Item {
                item_does(it, item::Deed::Come, record);
            }
            comes
        }
    }
}

/// `CScriptEntity::net_Spawn`: scripts can give it orders.
pub(crate) unsafe fn is_here(it: Object) -> bool {
    ordered::xr_rs_ordered_come(orders(it), true);
    it.show(true);
    it.enable(true);
    true
}

unsafe fn goes(it: Object, level: Level) {
    match level {
        Level::Plain | Level::Zone => plain::goes(it),
        Level::Scripted => {
            plain::goes(it);
            ordered::xr_rs_ordered_come(orders(it), false);
        }
        Level::Solid | Level::Item | Level::Rocket => body::goes(it),
        Level::Creature | Level::Rat => {}
        Level::Entity => it.as_living().goes(),
        Level::Person => {
            it.as_living().goes();
            ordered::xr_rs_ordered_come(orders(it), false);
        }
        Level::Player => {
            it.as_living().goes();
            Wearer::ends(it);
            owner::xr_rs_owner_goes(owner(it));
        }
        Level::Car | Level::Helicopter => {
            if level == Level::Car {
                ordered::xr_rs_ordered_come(orders(it), false);
            }
            it.as_living().goes();
            (*blast(it)).forget();
        }
    }
}

unsafe fn has_frame(it: Object, level: Level) {
    match level {
        Level::Item | Level::Rocket => body::item_has_frame(it),
        _ if level.is_plain() => {
            life::xr_rs_object_has_frame(it);
            if level == Level::Scripted {
                plays_ordered_motion(it);
            }
        }
        _ => {
            body::has_frame(it);
            if level.explodes() {
                explosion::frame(blast(it), it);
            }
        }
    }
}

/// `bfScriptAnimation`
pub(crate) unsafe fn plays_ordered_motion(it: Object) -> bool {
    if ordered::xr_rs_ordered_motion_ended(orders(it)) {
        obeys(it);
    }
    ordered::xr_rs_ordered_play_motion(orders(it))
}

unsafe fn thinks(it: Object, level: Level, milliseconds: u32) {
    life::xr_rs_object_thinks(it, milliseconds);
    if level.can_die() {
        it.as_living().ages();
    }
    if level == Level::Person {
        owner::xr_rs_owner_frame(owner(it));
    }
    if matches!(level, Level::Person | Level::Scripted) {
        obeys_if_led(it);
    }
}

unsafe fn saves(it: Object, level: Level, deed: Deed) {
    if level.is_plain() {
        return;
    }
    deed.packet().w_u8(solids::xr_rs_solid_state(it.solid())).expect(FULL);
    if level.is_alive() {
        crate::alive::ffi::xr_rs_mortal_saves(it, deed.packet());
    }
    if level.owns() {
        owner::xr_rs_owner_save(owner(it), deed.packet());
    }
    if level == Level::Item {
        item_does(it, item::Deed::Save, deed.with());
    }
}

unsafe fn loads(it: Object, level: Level, saved: *mut c_void) {
    if level.is_plain() {
        return;
    }
    solids::xr_rs_solid_loaded(streams::read(saved, |saved| saved.r_u8()).unwrap_or(0));
    if level.is_alive() {
        streams::read_rest(saved, |rest| crate::alive::ffi::xr_rs_mortal_loads(it, rest.as_ptr().cast(), rest.len() as i32));
    }
    if level.owns() {
        owner::xr_rs_owner_load(owner(it), saved);
    }
    if level == Level::Item {
        item_does(it, item::Deed::Load, saved);
    }
}

unsafe fn happens(it: Object, level: Level, deed: Deed) {
    let event = deed.which as u16;
    life::xr_rs_object_happens(it, deed.packet(), event);
    if level.can_die() && event == ev::DIE {
        let killer = deed.packet().r_u16().ok().and_then(find);
        it.dies(killer);
    }
    if level.owns() {
        owner::xr_rs_owner_event(owner(it), deed.packet(), event);
    }
    if level == Level::Item {
        Item::event(item(it), deed.packet(), event);
    }
    if level.explodes() {
        explosion::hears(blast(it), it, deed.packet(), event.into());
    }
}

unsafe fn is_hit(it: Object, level: Level, blow: *mut Blow) {
    match level {
        _ if level.is_plain() => {}
        _ if level.can_die() => it.as_living().is_hit(blow),
        _ => {
            body::is_hit(it, blow);
            if level == Level::Item {
                Item::is_hit(item(it), (*blow).power, (*blow).kind);
            }
        }
    }
}

unsafe fn reads(it: Object, level: Level, section: &CStr) {
    let text = section.as_ptr();
    life::reads(it, section);
    match level {
        Level::Zone => it.set_in_tree(IN_THE_WAY, true),
        Level::Entity | Level::Person | Level::Car | Level::Helicopter => it.as_living().reads(section),
        Level::Player => {
            it.as_living().reads(section);
            it.as_living().reads_material(section);
            owner::xr_rs_owner_read(owner(it), text);
            crate::scheduler::Planned::set_pace(it.planned(), 1, 1);
        }
        Level::Rocket => _ = it.deed(Deed::of(What::ReadsAgain, 0, text.cast_mut())),
        _ => {}
    }
    if level.is_carried() {
        item_does(it, item::Deed::Read, text.cast_mut().cast());
    }
}

/// `CInventoryOwner::reload`: it begins with nothing, and may wear what its section says.
pub(crate) unsafe fn owns_anew(it: Object, section: &CStr) {
    Owner::begins(owner(it), it);
    let config = config();
    let section = crate::weather_config::Section::new(&config, section);
    Wearer::allow(it, section.ask_text(c"attachable_items", false));
}

unsafe fn reads_again(it: Object, level: Level, section: &CStr) {
    let text = section.as_ptr();
    life::xr_rs_object_reads_again(it);
    if level.can_die() {
        it.as_living().reads_again(section);
    }
    if level.owns() {
        owns_anew(it, section);
    }
    if level.is_carried() {
        item_does(it, item::Deed::ReadAgain, text.cast_mut().cast());
    }
}

unsafe fn begins_again(it: Object, level: Level) {
    let as_item = || item_does(it, item::Deed::BeginAgain, null_mut());
    let as_object = || life::xr_rs_object_begins_again(it);
    let not_ready = || (*it.life()).may_go = false;
    let as_owner = || Owner::waits_for_nothing(owner(it));
    match level {
        Level::Plain | Level::Zone | Level::Solid | Level::Entity | Level::Helicopter => as_object(),
        Level::Creature | Level::Rat => {}
        Level::Item => {
            as_item();
            as_object();
            not_ready();
        }
        Level::Rocket => {
            as_object();
            not_ready();
            as_item();
        }
        Level::Car => {
            as_object();
            ordered::xr_rs_ordered_begin_again(orders(it));
        }
        Level::Scripted => {
            ordered::xr_rs_ordered_begin_again(orders(it));
            as_object();
        }
        Level::Person => {
            ordered::xr_rs_ordered_begin_again(orders(it));
            as_object();
            as_owner();
        }
        Level::Player => {
            let mover = (*support::of(it)).mover;
            walker::xr_rs_mover_appear(mover);
            walker::xr_rs_mover_belong_to(mover, it);
            as_object();
            as_owner();
            it.as_living().begins_on_ground();
        }
    }
}

unsafe fn forgets(it: Object, level: Level, other: *mut c_void) {
    let other = Object::new(other);
    match level {
        Level::Person => it.as_living().forgets(other),
        Level::Player => {
            it.as_living().forgets(other);
            let other = other.expect("something goes");
            support::xr_rs_support_forget(support::of(it), other);
        }
        Level::Car | Level::Helicopter => explosion::forget(blast(it), other.expect("something goes")),
        _ => {}
    }
}

unsafe fn looks_else(it: Object, level: Level) {
    if level.is_plain() {
        return life::xr_rs_object_looks_else(it);
    }
    // The body that the player left behind stays as it is.
    let kept = (level == Level::Player).then(|| it.body()).flatten();
    if kept.is_some() {
        (*it.solid()).set_shell(null_mut());
    }
    body::looks_else(it);
    if level.is_carried() && it.parent().is_some() {
        solids::scale_held(it.solid(), true);
    }
    if level.can_die() {
        crate::alive::ffi::xr_rs_mortal_looks_else(it);
    }
    if let Some(shell) = kept {
        (*it.solid()).set_shell(shell);
    }
}

/// `CInventoryItem::renderable_Render`
pub(crate) unsafe fn is_drawn_as_item(it: Object, scene: *mut Scene) {
    let tag = (*scene).tag;
    let mask = (*it.form()).bus_mask;
    if mask != 0 {
        (*scene).tag = tag | mask & xr_rs_sb_masks_live(bus::game(), &mut [0; 3]);
    }
    xr_rs_scene_add(scene, it.visual().cast(), &raw const (*it.form()).place);
    (*scene).tag = tag;
    models::seen_in(it.visual().cast(), (*crate::engine_device::data()).frame);
}

unsafe fn is_let_go(it: Object, kind: Kind, level: Level, as_it_goes: bool) {
    if level.is_carried() {
        item_does(it, item::Deed::BeforeFree, null_mut());
        solids::scale_held(it.solid(), false);
    }
    life::xr_rs_object_is_let_go(it);
    if level.is_carried() && !(*it.life()).may_go {
        body::item_is_shown(it, true);
        if !as_it_goes {
            is_thrown(it, kind);
        }
    }
}

unsafe fn is_free(it: Object, level: Level) {
    if matches!(level, Level::Item | Level::Rat) {
        item_does(it, item::Deed::IsFree, null_mut());
    }
    if level == Level::Rat && !it.is_useful() && it.has(bits::LOCAL) {
        plain::wants_to_go(it);
    }
    it.show(true);
}

// ---- what others ask of an object, whatever it is ----

impl Object {
    /// `cast_hud_item`
    pub(crate) fn is_for_hands(self) -> bool {
        self.whole_kind().is_some_and(Kind::is_for_hands)
    }

    fn kind_there(self) -> Kind {
        self.whole_kind().expect("an object is made with what Rust has of it")
    }

    /// `CanTake`
    unsafe fn can_be_taken(self, kind: Kind) -> bool {
        if kind.is_for_hands() { self.does(What::CanTake, 0, null_mut::<c_void>()) } else { (*item(self)).may_be_taken() }
    }

    /// `CanTake`, as its class says
    pub(crate) unsafe fn may_be_taken(self) -> bool {
        self.can_be_taken(self.kind_there())
    }

    /// `Useful`: would anybody take it?
    pub(crate) unsafe fn is_useful(self) -> bool {
        let kind = self.kind_there();
        match kind.level() {
            Level::Rat => !crate::crews::is_alive(self) && (*item(self)).may_be_taken(),
            _ => self.does(What::Useful, 0, null_mut::<c_void>()),
        }
    }

    /// `Die`
    pub(crate) unsafe fn dies(self, killer: Option<Object>) {
        self.is_told(Deed::of(What::Dies, 0, killer.map_or(null_mut(), Object::address)));
    }

    /// A deed as its class does it, as a virtual function would: itself if it [wants](crate::whole::Whole::WANTS) that, or [`usual`]
    pub(crate) unsafe fn is_told(self, deed: Deed) -> bool {
        // Nothing comes to an object while it is made.
        let Some(kind) = self.whole_kind() else { return false };
        if xr_rs_whole_class(kind).wants(deed.what) { self.deed(deed).unwrap_or(false) } else { usual(self, kind, deed) }
    }
}

exports! {
    fn xr_rs_whole_is_told(it: Object, what: What, which: u32, with: *mut c_void) -> bool { it.is_told(Deed::of(what, which, with)) }
}
