//! What others ask of an object, whatever it is: how large it is, whether it is saved or thinks, who sees it. Each class of C++ answered in
//! its own way, with a virtual function; here one function has the answers of all. What an object *does* is a
//! [`Deed`], in [`crate::levels`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::collide_form::Form;
use crate::common_npc::Npc;
use crate::engine_core::program;
use crate::engine_device::data;
use crate::engine_rest::point_in_box;
use crate::game_settings::g_ai_use_old_vision;
use crate::hit::Blow;
use crate::items::canister::Canister;
use crate::items::gun::Gun;
use crate::items::hand_calls::Hand;
use crate::items::holdable::HIDDEN;
use crate::items::item::Item;
use crate::items::owner::Owner;
use crate::levels::Level;
use crate::math::random::random_dir;
use crate::math::{Sphere, Vec3};
use crate::mutants::beast::Beast;
use crate::mutants::rats::Rat;
use crate::net_packet::{NetPacket, NET_PACKET_SIZE_LIMIT};
use crate::object::Object;
use crate::player::{face as players, Played};
use crate::ragdoll::support::{self, xr_rs_support_is_dying};
use crate::scheduler::{Planned, Table};
use crate::scripts::listeners::xr_rs_listeners_are_saved;
use crate::solids::ladder::Ladder;
use crate::spatial::Space;
use crate::stalkers::face::Stalker;
use crate::stalkers::fighter::Setting;
use crate::things::bits;
use crate::way_out::{xr_rs_way_out_has_changed, WayOut};
use crate::whole::{is, xr_rs_whole_class, Deed, Kind, Struck, What};
use core::ptr::null_mut;

const EPS: f32 = 0.05;
/// `BI_NONE`
const NO_BONE: u16 = u16::MAX;
const NOBODY: u16 = u16::MAX;
const FULL: &str = "NET_Packet overflow: write exceeds 16 KB packet limit";

// SAFETY of all of these: the object is there, and has been made.
impl Object {
    fn level(self) -> Option<Level> {
        self.whole_kind().map(Kind::level)
    }
    fn is_one(self, kind: Kind) -> bool {
        self.whole_kind() == Some(kind)
    }
    /// One of [`is`]
    fn has_trait(self, which: u32) -> bool {
        self.whole_kind().is_some_and(|kind| xr_rs_whole_class(kind).is(which))
    }

    // ---- where it is and how large ----

    /// `UsedAI_Locations`: does it stand on the map of the level?
    pub(crate) fn uses_cells(self) -> bool {
        const USES_CELLS: u32 = 1 << 7; // `CSE_ALifeObject::flUsedAI_Locations`
        !self.has_trait(is::WITHOUT_CELLS)
            && match self.whole_kind() {
                Some(Kind::Bolt | Kind::Scripted) => false,
                Some(kind) if kind == Kind::Trader || kind.level().is_npc() => true,
                _ => unsafe { (*self.life()).server_flags & USES_CELLS != 0 },
            }
    }
    /// `can_validate_position_on_spawn`: may it be put on the ground when it comes?
    pub(crate) fn may_be_moved(self) -> bool {
        !matches!(self.whole_kind(), Some(Kind::Player | Kind::SmartCover))
    }
    /// `use_parent_ai_locations`: is it where its parent is, as long as it has one?
    pub(crate) unsafe fn goes_with_parent(self) -> bool {
        let Some(kind) = self.whole_kind() else { return true };
        match kind {
            Kind::SmartCover => false,
            Kind::Torch => self.parent().is_none(),
            _ => match kind.level() {
                Level::Item | Level::Rocket | Level::Rat => {
                    !(*Item::of(self).expect("something to carry")).is_on && (!kind.is_for_hands() || Hand::of(self).is_none_or(|hand| hand.state().state == HIDDEN))
                }
                _ => true,
            },
        }
    }
    /// `Center` and `Radius`: with the weapon in his hands, if it is somebody
    pub(crate) fn bounds_now(self) -> Sphere {
        // SAFETY: as above
        unsafe {
            match self.whole_kind() {
                Some(Kind::Ladder) => {
                    return Sphere::new(self.position(), self.whole::<Ladder>().map_or(EPS, |ladder| (*ladder).radius()));
                }
                Some(kind) if kind.has_a_form() => {
                    if let Some(form) = Form::of(self.shape()) {
                        let ball = form.sphere();
                        let middle = if kind == Kind::Mincer { self.position() } else { self.place().transform_tiny(ball.p) };
                        return Sphere::new(middle, ball.r);
                    }
                }
                _ => {}
            }
            let (Some(center), Some(mut radius)) = (self.center(), self.radius()) else { return Sphere::new(self.position(), EPS) };
            if matches!(self.whole_kind(), Some(Kind::Player | Kind::Stalker)) {
                radius += self.gun_in_hands().map_or(0.0, |gun| gun.bounds_now().r);
            }
            Sphere::new(center, radius)
        }
    }
    /// The weapon that somebody with an inventory holds
    unsafe fn gun_in_hands(self) -> Option<Object> {
        let active = Owner::bag(Owner::of(self)?).in_use();
        active.is_there().then(|| active.object()).filter(|gun| gun.is_one(Kind::Gun))
    }

    /// `spatial_register`, `spatial_unregister`: the tree of the level has it where it is now, or nowhere.
    pub(crate) fn enter_space(self, on: bool) {
        unsafe {
            let it = self.in_tree();
            if !on {
                return Space::leave(it);
            }
            (*it).set_ball(self.bounds_now());
            Space::enter(it);
        }
    }

    /// `get_new_local_point_on_mesh`: a point of it to look at, by chance. [`Self::point_now`] tells where that is.
    pub(crate) fn new_point(self) -> (u16, Vec3) {
        let (mut bone, mut place) = (0, Vec3::ZERO);
        let is_alive = self.level().is_some_and(Level::is_alive);
        if is_alive && g_ai_use_old_vision.get() == 0 && unsafe { crate::alive::ffi::xr_rs_mortal_find_spot(self, &mut bone, &mut place) } {
            return (bone, place);
        }
        (NO_BONE, random_dir(program::random()) * 0.7)
    }
    /// `get_last_local_point_on_mesh`: where such a point is in the world
    pub(crate) fn point_now(self, bone: u16, mut point: Vec3) -> Vec3 {
        if bone != NO_BONE && self.level().is_some_and(Level::is_alive) {
            unsafe { crate::alive::ffi::xr_rs_mortal_on_bone(self, bone, &mut point) };
            return point;
        }
        let form = unsafe { Form::of(self.shape()) }.expect("who is looked at has a form");
        point_in_box(&self.place(), &form.around(), point)
    }

    // ---- when it is asked to do something ----

    /// `register_schedule`: does it think?
    pub(crate) fn is_planned(self) -> bool {
        !self.has_trait(is::THOUGHTLESS)
            && match self.whole_kind() {
                None => true,
                Some(Kind::Restrictor | Kind::Torrid) => false,
                Some(kind) if kind.level().is_plain() => true,
                _ => unsafe { (*self.solid()).is_scheduled },
            }
    }
    /// `shedule_register`, `shedule_unregister`
    pub(crate) fn plan(self, on: bool) {
        unsafe { Planned::plan(self.planned(), on, false) }
    }
    /// `AlwaysTheCrow`: does it have frames wherever it is?
    pub(crate) unsafe fn is_lively(self) -> bool {
        let Some(kind) = self.whole_kind() else { return false };
        if kind == Kind::Stalker {
            return xr_rs_support_is_dying(support::of(self));
        }
        let class = xr_rs_whole_class(kind);
        class.is(is::LIVELY) || class.wants(What::Lively) && self.does(What::Lively, 0, null_mut::<()>())
    }

    // ---- what is told of it ----

    /// `net_Relevant`: do other computers and records of the game hear of it?
    pub(crate) unsafe fn is_sent(self) -> bool {
        let is_known = match self.level() {
            Some(Level::Player) => return self.has(bits::FROM_SERVER) || self.is_local(),
            // At first there is nothing to tell.
            Some(level) if level.is_npc() => !(*Npc::of(self).expect("a creature").moments).0.is_empty(),
            _ => true,
        };
        is_known && self.is_local()
    }
    /// `net_Export`, with its number and length before it. How much still fits in the packet
    pub(crate) unsafe fn tells(self, packet: &mut NetPacket) -> u32 {
        packet.w_u16(self.id()).expect(FULL);
        let position = packet.w_chunk_open8().expect(FULL);
        match self.whole_kind() {
            Some(Kind::Crow | Kind::Phantom | Kind::Trader | Kind::Player) => _ = self.does(What::Exports, 0, (&raw mut *packet)),
            Some(kind) if kind.level().is_npc() => _ = self.does(What::Exports, 0, (&raw mut *packet)),
            Some(Kind::Loose | Kind::Destroyable | Kind::Pane | Kind::Stand) => _ = self.does(What::Export, 0, (&raw mut *packet)),
            Some(kind) if kind.level() == Level::Item => _ = self.does(What::Tells, 0, (&raw mut *packet)),
            _ => {}
        }
        packet.w_chunk_close8(position).expect(FULL);
        NET_PACKET_SIZE_LIMIT as u32 - packet.w_tell()
    }
    /// `net_SaveRelevant`: is there something of it to save?
    pub(crate) unsafe fn is_saved(self) -> bool {
        let usual = || self.has_trait(is::SAVED) || xr_rs_listeners_are_saved(self.listeners());
        let Some(kind) = self.whole_kind() else { return usual() };
        match kind {
            Kind::WayOut => xr_rs_way_out_has_changed(&*self.whole::<WayOut>().expect("a way out")) || usual(),
            Kind::Helicopter => usual() && self.body().is_some() || (*self.whole::<crate::helicopter::Heli>().expect("a helicopter")).has_exploded(),
            _ => kind.level().is_alive() || kind.level() == Level::Item || usual(),
        }
    }

    // ---- how it is seen ----

    /// `renderable_ShadowGenerate` or `renderable_ShadowReceive`
    pub(crate) fn has_shadows(self) -> bool {
        !self.is_one(Kind::Crow)
    }
    /// `GetHotness`, `GetTransparency` and `GetGlowing`. The thread that draws asks.
    pub(crate) unsafe fn looks(self) -> Vec3 {
        let Some(level) = self.level() else { return Vec3::ZERO };
        let beast = self.whole::<Beast>().map(|beast| &*beast);
        let is_cold = || crate::graphics::settings::heat_vision_zombie_cold.get() != 0 && beast.is_some_and(|beast| beast.is_a_zombie());
        let heat = if level.can_die() && !is_cold() { crate::alive::ffi::xr_rs_mortal_hotness(self) } else { 0.0 };
        let transparency = if beast.is_some_and(|beast| beast.is_transparent()) { 1.0 } else { 0.0 };
        let gun = if level.can_die() { self.gun_in_hands() } else { Some(self) };
        let glow = gun.and_then(|gun| gun.whole::<Gun>()).map_or(0.0, |gun| (*gun).heat());
        Vec3::new(heat, transparency, glow)
    }

    // ---- what happens to it ----

    /// `spawn_supplies`: what it has with it when it comes
    pub(super) unsafe fn is_supplied(self) {
        if self.is_one(Kind::Player) {
            return;
        }
        let ini = (*self.life()).ini.cast::<crate::engine_core::configs::Ini>();
        if !ini.is_null() && crate::alife::game::life().is_null() {
            super::get_supplies(self, &*crate::engine_core::configs::config_of(ini));
        }
        if matches!(self.whole_kind(), Some(Kind::Trader | Kind::Stalker)) {
            Owner::gets_bolt(Owner::of(self).expect("somebody who has things"));
        }
    }
    /// `SetHitInfo`: the player knows who it was.
    pub(super) unsafe fn learns_who_hit(self, who: Option<Object>, weapon: Option<Object>) {
        if let Some(player) = self.whole::<Played>() {
            let number = |of: Option<Object>| of.map_or(NOBODY, Object::id);
            (*player).learns_who_hit(number(who), number(weapon));
        }
    }
    /// `PHHit`: a hit pushes its body.
    pub(super) unsafe fn is_pushed(self, blow: *mut Blow) {
        match self.level() {
            Some(Level::Car | Level::Helicopter) => _ = self.does(What::Pushed, 0, blow),
            _ => super::body::xr_rs_solid_is_pushed(self, blow),
        }
    }
    /// `HitSignal`: somebody feels a hit.
    pub(crate) unsafe fn feels(self, blow: &Struck) {
        let hit = &*blow.hit;
        match self.whole_kind() {
            Some(Kind::Player) => players::xr_rs_player_flinches(self.whole::<Played>().expect("the player"), blow.lost, &blow.from, hit.bone),
            Some(Kind::Rat) => (*self.whole::<Rat>().expect("a rat")).feels(),
            Some(Kind::Crow | Kind::Phantom | Kind::Trader) => _ = self.does(What::Struck, 0, null_mut::<()>()),
            _ => {
                if let Some(beast) = self.whole::<Beast>() {
                    (*beast).feels(blow.lost, blow.from, hit.who.map_or(null_mut(), Object::address).cast_const(), hit.bone as i16);
                }
            }
        }
    }
    /// `on_before_change_team`, `on_after_change_team`
    pub(crate) unsafe fn changes_squad(self, is_there: bool) {
        if let Some(stalker) = self.whole::<Stalker>() {
            if is_there { (*stalker).has_joined_squad() } else { (*stalker).leaves_squad() }
        }
    }
}

impl Kind {
    /// Its size is that of its form, which the server tells: `XrRsWholeShape`
    fn has_a_form(self) -> bool {
        self.level() == Level::Zone || matches!(self, Kind::Restrictor | Kind::ScriptZone | Kind::SmartZone | Kind::SmartCover | Kind::WayOut)
    }
}

// ---- for the scheduler ----

/// Of an object, instead of the one that C++ has given it as an `ISheduled`
pub(crate) static THINKS: Table = Table::new(scale, update, needed);

unsafe extern "C-unwind" fn scale(it: usize) -> f32 {
    const FAR: f32 = 200.0;
    let it = Object::of_planned(it);
    if it.whole::<Stalker>().is_some_and(|stalker| (*(*stalker).parts()).fighter.get(Setting::SniperUpdateRate) != 0) {
        return 0.0;
    }
    (*data()).numbers.position.distance_to(it.position()) / FAR
}
unsafe extern "C-unwind" fn update(it: usize, milliseconds: u32) {
    Object::of_planned(it).is_told(Deed::of(What::Think, milliseconds, null_mut::<()>()));
}
unsafe extern "C-unwind" fn needed(it: usize) -> bool {
    let it = Object::of_planned(it);
    !it.goes() || it.whole::<Canister>().is_some_and(|canister| (*canister).is_lit())
}
