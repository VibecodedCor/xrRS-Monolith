//! What a stalker does with things: which he takes, keeps and sells, what he touches and notices, and what scripts order him
//! to look at and to do with one. From `ai_stalker_alife.cpp`, `ai_stalker_events.cpp`, `ai_stalker_feel.cpp`,
//! `ai_stalker_misc.cpp` and `ai_stalker_script_entity.cpp`.

use super::fighter::{Host, Setting, Told};
use super::looks::{sort, Look};
use super::parts::{Item, Parts};
use super::world::*;
use crate::configs::SharedStr;
use crate::game_server::events::ev;
use crate::graphics::hands as models;
use crate::items::{device::HandDevice, torch::HeadTorch};
use crate::mutants::settings::if_there;
use crate::net_packet::NetPacket;
use super::squads::{ffi as squads, Sort as Reaction};
use crate::crews::ratings::judge;
use crate::object::{Kind, Object};
use crate::rules::dangers::{self, Ask as Danger};
use crate::rules::npc_items::{self, Ask as Goods};
use crate::npc_memory::dangers::Danger as Threat;
use crate::npc_memory::mind::World;
use crate::rules::voices::Occasion;
use crate::rules::orders::{self, Ask as Order, Touch};
use crate::rules::voices::is_reaction_due;
use crate::rules::Game;
use crate::scripts::calls::Function;
use crate::scripts::engine::engine;
use crate::scripts::errors::Kind as Sort;
use crate::scripts::orders::{Handling, Look as Watch};
use crate::weather_config::Section;
use crate::whole;
use core::cell::Cell;
use core::ffi::CStr;
use core::ptr::null_mut;
use std::sync::OnceLock;

/// `STYPE_VISIBLEFORAI`
const SEEN_BY_NPCS: u32 = 1 << 3;
/// The rules call the thing that is not in the list yet, or just got there, so.
const NEW: u32 = u32::MAX;
/// He speaks of a corpse again after this time, and of a grenade at once.
const MOURNS: u32 = 2000;
/// `XrRsRating`, by [`Worth`](npc_items)
const WORTHS: [usize; 4] = [ITEM_VALUE, SMALL_WEAPON, MAIN_WEAPON, 9];
const ITEM_VALUE: usize = 7;
const SMALL_WEAPON: usize = 139;
const MAIN_WEAPON: usize = 138;

/// `CWeapon::eReload`
const RELOADS: u32 = 7;

/// The first of the lists of things by rank that names a weapon
fn rank_of(section: &CStr) -> u32 {
    static RANKS: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    let ranks = RANKS.get_or_init(|| {
        // SAFETY: the configs stay.
        let config = unsafe { whole::config() };
        let of = |name| Section::new(&config, name).text(c"available_items").to_vec();
        [c"rank_0", c"rank_1", c"rank_2", c"rank_3", c"rank_4"].map(of).into()
    });
    let name = section.to_bytes();
    let has = |rank: &Vec<u8>| name.is_empty() || rank.windows(name.len()).any(|part| part == name);
    ranks.iter().position(has).unwrap_or(0) as u32
}

impl Parts {
    /// Its own section, or that of a thing
    unsafe fn setting<T: crate::mutants::settings::Value>(&self, key: &CStr) -> Option<T> {
        let (config, section) = (whole::config(), self.object.section());
        if_there(&Section::new(&config, section.c_str().unwrap_or_default()), key)
    }

    /// The kinds of ammo that a weapon takes. None for other things
    pub(super) unsafe fn ammo_of(&self, weapon: Item) -> &[SharedStr] {
        gun(weapon).map_or(&[], |gun| gun.ammo_kinds())
    }

    pub(super) unsafe fn section_of(&self, item: Item) -> SharedStr {
        self.look_at(item).object.expect("a thing is an object").section()
    }

    unsafe fn is_ammo_for(&self, item: Item, weapon: Item) -> bool {
        let section = self.section_of(item);
        self.ammo_of(weapon).iter().any(|ammo| ammo.c_text() == section.c_text())
    }

    // ---- what he would sell ----

    /// `tradable_item`
    unsafe fn is_tradable(&self, item: Item) -> bool {
        let game = |what, _, _| match what {
            Goods::IsForNpcs => is_for_npcs(item).into(),
            Goods::IsPda => owner_of_pda(item).is_some().into(),
            Goods::IsOwnPda => (owner_of_pda(item) == Some(self.object.id())).into(),
            Goods::IsWanted => self.is_in_trade(item, true).into(),
            _ => 0,
        };
        npc_items::is_tradable(Game(&game))
    }

    /// `can_sell`
    unsafe fn sells(&self, item: Item) -> bool {
        if self.setting(c"is_trader") == Some(true) {
            return self.is_tradable(item);
        }
        let things = self.things();
        let thing = |i: u32| things.get(i as usize).expect("he has it");
        let rate = |i: u32, what| {
            (judge().here().him, judge().here().item) = (Some(self.object), self.look_at(thing(i).item()).object);
            judge().rate(what).to_bits()
        };
        let ask = |what, a, b| match what {
            Goods::Count => things.len() as u32,
            Goods::IsTradable => self.is_tradable(thing(a).item()).into(),
            Goods::Id => thing(a).id().into(),
            Goods::Money => self.owner().money,
            Goods::Cost => price(thing(a).item()),

            // about something that he may sell
            Goods::OfferType => {
                (judge().here().him, judge().here().item) = (Some(self.object), self.look_at(thing(a).item()).object);
                judge().item_weapon()
            }
            Goods::OfferWorth => rate(a, WORTHS[b as usize] as u32),
            Goods::IsOfferInSlot => thing(a).is_in_slot().into(),
            Goods::IsDetector => HandDevice::of(thing(a).object()).is_some_and(HandDevice::is_detector).into(),
            Goods::UsesAmmo => (!self.ammo_of(thing(a).item()).is_empty()).into(),
            Goods::IsAmmoFor => self.is_ammo_for(thing(a).item(), thing(b).item()).into(),
            _ => 0,
        };
        let id = self.look_at(item).object.map_or(0, |object| object.id());
        self.fighter.sells(id.into(), &Host { ask: &ask, told: &Told::default() })
    }

    /// `AllowItemToTrade`
    pub(crate) unsafe fn offers(&self, item: Item) -> bool {
        if self.does_live() { self.sells(item) } else { self.is_in_trade(item, false) }
    }

    // ---- which weapons he takes, and which he keeps ----

    /// `weapon_answer`: what the rules about weapons ask. `new` is not in the list of what he has yet, or just got there.
    unsafe fn with_weapons<T>(&self, new: Item, rules: impl FnOnce(Game<Goods>) -> T) -> T {
        let things = self.things();
        let thing = |i: u32| if i == NEW { new } else { things.get(i as usize).map_or(null_mut(), |thing| thing.item()) };
        let ammo = Cell::new(SharedStr::NULL.c_text());
        let game = |what, a: u32, b: u32| {
            match what {
                Goods::Count => return things.len() as u32,
                Goods::IsNew => return (thing(a) == new).into(),
                Goods::IsWeapon => return self.look_at(thing(a)).is_weapon.into(),
                Goods::WeaponType => return self.look_at(thing(a)).kind,
                Goods::IsCarriedAmmoFor => return self.is_ammo_for(thing(a), thing(b)).into(),
                Goods::Condition => return self.look_at(thing(a)).condition.to_bits(),
                Goods::Rank => return rank_of(self.section_of(thing(a)).c_str().unwrap_or_default()),
                Goods::AmmoTypes => return self.ammo_of(thing(a)).len() as u32,
                Goods::LookAtAmmo => ammo.set(self.ammo_of(thing(a))[b as usize].c_text()),
                Goods::TakesThisAmmo => return self.ammo_of(thing(a)).iter().any(|type_| type_.c_text() == ammo.get()).into(),
                Goods::IsThisAmmo => return (self.section_of(thing(a)).c_text() == ammo.get()).into(),
                Goods::Destroy => {
                    if let Some(object) = self.look_at(thing(a)).object {
                        object.send_event(ev::DESTROY, |_| {});
                    }
                }
                Goods::Drop => discard(thing(a)),
                _ => {}
            }
            0
        };
        rules(Game(&game))
    }

    pub(crate) unsafe fn can_take(&self, item: Item) -> bool {
        self.with_weapons(item, |game| npc_items::can_take(game))
    }

    /// `on_after_take`
    unsafe fn sort_weapons(&self, new: Object) {
        if !self.does_live() || !self.setting(c"use_single_item_rule").unwrap_or(true) || !new.is(Kind::Weapon) {
            return;
        }
        if let Some(item) = new.part(Kind::InventoryItem) {
            self.with_weapons(item.as_ptr(), |game| npc_items::drop_rivals(game));
        }
    }

    // ---- he gets and loses things ----

    /// `OnEvent`, after all others have heard of it
    pub(super) unsafe fn hear(&self, event: u16, packet: &mut NetPacket) {
        let is_gain = matches!(event, ev::TRADE_BUY | ev::TAKE);
        if !is_gain && !matches!(event, ev::TRADE_SELL | ev::REJECT) {
            return;
        }
        let thing = packet.r_u16().ok().and_then(|id| whole::game().find_any(id));
        if is_gain {
            return self.get(thing.expect("he gets something that is there"));
        }
        // How can this happen?
        let Some(thing) = thing else { return };
        let is_doomed = !packet.r_eof() && packet.r_u8().is_ok_and(|yes| yes != 0);
        self.lose(thing, is_doomed, event == ev::TRADE_SELL || is_doomed);
    }

    unsafe fn get(&self, thing: Object) {
        let game = |what, _, _| {
            match what {
                Order::CanTake => return self.has_room_for(thing).into(),
                Order::Receive => self.receive(thing),
                Order::HoldsNothing => return self.active().is_null().into(),
                Order::IsControlled => return self.is_controlled().into(),
                Order::IsShooter => return (thing.is(Kind::Weapon) || thing.is(Kind::Helicopter)).into(),
                Order::Hold => {
                    self.handle_thing(orders::object::IDLE, Some(thing));
                }
                Order::AfterTake => self.sort_weapons(thing),
                Order::Refuse => self.give_up(thing),
                _ => {}
            }
            0
        };
        orders::get(Game(&game));
    }

    pub(super) unsafe fn give_up(&self, thing: Object) {
        self.object.send_event(ev::REJECT, |packet| packet.w_u16(thing.id()).expect("it is short"));
    }

    /// `generate_take_event`
    pub(super) unsafe fn take(&self, thing: Object) {
        self.object.send_event(ev::TAKE, |packet| packet.w_u16(thing.id()).expect("it is short"));
    }

    // ---- what he touches ----

    unsafe fn touch_of(&self, object: Object) -> Touch {
        Touch {
            is_self: object == self.object,
            is_item: object.is(Kind::InventoryItem),
            is_anomaly: object.is(Kind::CustomZone),
            is_visible: object.sorts() & SEEN_BY_NPCS != 0,
            die_in_anomalies: crate::game_settings::g_ai_die_in_anomaly.get() != 0,
        }
    }

    /// `feel_touch_on_contact`: whether something may touch him, most of all an anomaly
    pub(crate) unsafe fn may_be_touched(&self, object: Object) -> bool {
        orders::is_touched(&self.touch_of(object), self.fighter.get(Setting::IsHurtByAnomalies) != 0)
    }

    fn minds_anomalies(&self) -> bool {
        self.fighter.get(Setting::MindsAnomalies) != 0
    }

    /// Whether he feels it at all
    pub(super) unsafe fn notices(&self, object: Object) -> bool {
        orders::notices_touch(&self.touch_of(object), self.fighter.get(Setting::TakesItems) != 0, self.minds_anomalies())
    }
    /// Whether it may touch him
    pub(crate) unsafe fn is_touched(&self, object: Object) -> bool {
        orders::is_touched(&self.touch_of(object), self.fighter.get(Setting::IsHurtByAnomalies) != 0)
    }

    /// `feel_touch_new`
    pub(super) unsafe fn touch(&self, object: Object) {
        if !self.does_live() {
            return;
        }
        let touch = self.touch_of(object);
        let item = object.part(Kind::InventoryItem).map_or(null_mut(), |item| item.as_ptr());
        let game = |what, _, _| match what {
            Order::IsCriticallyWounded => self.is_badly_wounded().into(),
            Order::IsUseful => is_for_npcs(item).into(),
            Order::CanTake => self.can_take(item).into(),
            Order::DoesScriptForbid => {
                let script = Function::find_for::<bool>(b"_G.CAI_Stalker__OnBeforeOwnershipTake");
                script.is_some_and(|may| !may.ask::<bool>((self.face(), self.face_of(Some(object))))).into()
            }
            Order::Take => {
                self.take(object);
                0
            }
            _ => 0,
        };
        let is_wounded = self.fighter.get(Setting::IsWounded) != 0;
        if orders::touch(&touch, self.minds_anomalies(), is_wounded, Game(&game)) {
            self.fighter.leave(object.address());
        }
    }

    // ---- what he sees ----

    /// `useful`: he sees something that lies around or flies. Does he want it?
    pub(super) unsafe fn wants(&self, thing: Object) -> bool {
        let thrower = Cell::new(None);
        let thrower_id = || thrower_of(thing);
        let game = |what, _, _| {
            match what {
                Danger::IsExplosive => return thing.is(Kind::Explosive).into(),
                Danger::IsItem => return thing.is(Kind::InventoryItem).into(),
                Danger::AvoidPlace => {
                    if let Some(squad) = self.squad() {
                        let place = thing.position_pointer();
                        squads::xr_rs_stalker_squad_avoid(squad, thing.address(), place, 60_000_000, 10.0, u64::MAX, core::ptr::null());
                    }
                }
                Danger::IsThrown => return (thrower_id() != u16::MAX).into(),
                Danger::Register => {
                    let grenade = grenade(Some(thing));
                    if let Some(squad) = self.squad() {
                        squads::xr_rs_stalker_squad_add_grenade(squad, thing.address(), grenade.end, core::ptr::null());
                    }
                }
                Danger::IsThrowerThere => {
                    let who = whole::game().find_any(thrower_id());
                    thrower.set(who.filter(|who| who.is(Kind::EntityAlive)));
                    return thrower.get().is_some().into();
                }
                Danger::AddGrenade => {
                    let danger = Threat {
                        virtual_table: 0,
                        object: thrower.get().map_or(0, |who| who.address() as usize),
                        dependent_object: thing.address() as usize,
                        position: thing.position(),
                        time: now(),
                        kind: crate::npc_memory::dangers::GRENADE,
                        perceived: 0,
                    };
                    self.mind().add_danger(&danger, World::of(self.mind()));
                }
                Danger::IsWanted => return self.mind().may_want(thing).into(),
                Danger::IsBolt => return crate::items::missile::is_bolt(thing).into(),
                Danger::CanTake => return self.has_room_for(thing).into(),
            }
            0
        };
        dangers::look_at_thing(Game(&game))
    }

    /// `react_on_grenades`, `react_on_member_death`
    pub(super) unsafe fn react_to(&self, grenade: bool) {
        self.react(if grenade { Reaction::Grenade } else { Reaction::Corpse })
    }

    pub(super) unsafe fn take_left(&self, thing: Option<Object>) {
        if let Some(thing) = thing.filter(|thing| self.fighter.take_left(thing.address())) {
            self.take(thing);
        }
    }

    unsafe fn react(&self, to: Reaction) {
        let mut since = 0u32;
        let Some(squad) = self.squad() else { return };
        let Some(object) = Object::new(squads::xr_rs_stalker_squad_reaction(squad, self.it, to, &mut since)) else { return };
        let (pause, occasion) = match to {
            Reaction::Corpse => (MOURNS, Occasion::MemberDown),
            Reaction::Grenade => (0, Occasion::Grenade),
        };
        if !is_reaction_due(since, pause, now()) {
            return;
        }
        self.talk(occasion, Some(object), core::ptr::null(), [0; 4]);
        if let Reaction::Corpse = to {
            if let Some(told) = Function::find(b"_G.CAI_Stalker__OnMemberDeathReaction") {
                let lives = self.stalker(Some(object)).is_some_and(|member| member.does_live());
                told.call((self.face(), self.face_of(Some(object)), lives));
            }
        }
        squads::xr_rs_stalker_squad_has_reacted(squad, self.it, to);
    }

    // ---- what scripts order ----

    /// `bfAssignWatch`. Is there more to come?
    pub(super) unsafe fn obey_look(&self, order: &mut Watch) -> bool {
        let look = |order: &Watch| {
            // To shoot at a place he turns his whole body to it.
            let (kind, body) = match order.kind as u32 {
                sort::FIRE_POSITION => (sort::POSITION, true),
                kind => (kind, false),
            };
            self.looks.set(Look::new(kind, order.at, Default::default(), body, false))
        };
        let goal = order.goal();
        let mut is_done = order.is_done;
        let order = Cell::from_mut(order);
        let game = |what, is_current: u32, _| {
            let order = &mut *order.as_ptr();
            let head = self.head.read_unaligned();
            let head = if is_current != 0 { head.current } else { head.target };
            match what {
                Order::LookAtObject => {
                    let object = Object::new(order.object).expect("a script looks at something that is there");
                    order.at = match order.bone.text().0 {
                        bone if bone.is_null() || *bone == 0 => object.center().expect("it has a model"),
                        bone => {
                            let bones = models::bones(object.visual().cast());
                            let turned = models::Instance::matrices(models::instance(bones, models::find(bones, bone))).0;
                            object.place().mul_43(&*turned).c
                        }
                    };
                    look(order);
                }
                Order::Look => look(order),
                Order::LookAhead => order.kind = sort::CURRENT_DIRECTION as i32,
                Order::HeadYaw => return head.yaw.to_bits(),
                Order::HeadPitch => return head.pitch.to_bits(),
                _ => {}
            }
            0
        };
        let goes_on = orders::look(&mut is_done, goal, Game(&game));
        (*order.as_ptr()).is_done = is_done;
        goes_on
    }

    /// `bfAssignObject`. `is_wanted`: so says the class before. Is there more to come?
    pub(super) unsafe fn obey_handling(&self, order: &mut Handling, is_wanted: bool) -> bool {
        let object = Object::new(order.object);
        let the_object = || object.expect("the rules have asked whether there is one");
        let item = object.and_then(|object| object.part(Kind::InventoryItem)).map_or(null_mut(), |item| item.as_ptr());
        let shots = order.shots as usize;
        let held = || self.look_at(self.active());
        let game = |what, a: u32, hand: u32| {
            match what {
                Order::IsWanted => return is_wanted.into(),
                Order::HasThing => return object.is_some().into(),
                Order::IsItem => return (!item.is_null()).into(),
                Order::HasActiveItem => return (!self.active().is_null()).into(),
                Order::SetGoal => {
                    let thing = match hand {
                        0 => None,
                        1 => self.look_at(item).object,
                        _ => held().object,
                    };
                    self.handle_thing(a, thing);
                }
                Order::IsGoalReached => return self.has_handled().into(),
                Order::IsCarried => return the_object().parent().is_some().into(),
                Order::IsMagazined => return held().object.is_some_and(|held| crate::items::gun::Arm::is_one_of(held, crate::items::states::kind::MAGAZINED)).into(),
                Order::SetQueue => {
                    gun(self.active()).expect("a weapon").shoot_at_once(shots as i32);
                }
                Order::HasWeapon => return held().is_weapon.into(),
                Order::LoadedAmmo => return held().ammo as u32,
                Order::SpareAmmo => return gun(self.active()).expect("a weapon").ammo_left() as u32,
                Order::IsActiveItem => return (held().object.map(|held| held.id()) == Some(the_object().id())).into(),
                Order::IsReloading => return (held().state == RELOADS).into(),
                Order::IsTorch => return the_object().is(Kind::Torch).into(),
                Order::SwitchTorch => {
                    HeadTorch::of(the_object()).expect("a torch").switch(a != 0);
                }
                Order::HasInInventory => return self.bag.by_name(the_object().name().c_str().unwrap_or_default()).is_there().into(),
                Order::Take => self.touch(the_object()),
                Order::Drop => {
                    if the_object().parent() == Some(self.object) {
                        self.give_up(the_object());
                    }
                }
                Order::Complain => {
                    let text: &[u8] = match a {
                        0 => b"cannot reload active item because it is not selected!",
                        1 => b"item is already in the inventory!",
                        _ => b"item is not in the inventory!",
                    };
                    engine().script_log(Sort::Error, text);
                }
                _ => {}
            }
            0
        };
        orders::handle(&mut order.is_done, order.action as u32, Game(&game))
    }
}
