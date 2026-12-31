//! What a stalker's hands ask of the game, `CObjectHandler`: his things, the bones that hold a weapon, his torch and the ammo that he gets for
//! nothing. What he does with them, and in which order, is in [`hands`](super::hands).

use super::animations::ffi::xr_rs_stalker_animations_await_hands;
use super::fighter::Setting;
use super::hands::{CHost, Hands, Held, Sort, World};
use super::parts::{Item, Parts};
use super::world::*;
use super::plans::News;
use crate::engine_settings::g_ai_unlimited_ammo;
use crate::gear::wearer::Wearer;
use crate::graphics::hands as models;
use crate::items::states::state;
use crate::items::torch::HeadTorch;
use crate::object::{Kind, Object};
use crate::rules::handler::Ask;
use crate::weather_config::Section;
use core::cell::Cell;
use core::ffi::c_void;
use core::ptr::null_mut;

/// What he presses with the thing that he has in his hands, by the numbers of `EGameActions`
#[derive(Clone, Copy)]
#[repr(u32)]
pub(super) enum Button {
    /// `kWPN_FIRE`
    Fire = 30,
    /// `kWPN_ZOOM`
    Zoom = 31,
    /// `kWPN_RELOAD`
    Reload = 34,
}

/// How many shots and how long to wait between them, if nobody says it
pub(super) const ANY_SHOTS: [u32; 4] = [u32::MAX, u32::MAX, 300, 300];

/// For the log, by [`HandAct`](crate::rules::plans::HandAct)
const NAMES: [&str; 33] = [
    "show", "", "hide", "drop", "strapping", "strapping to idle", "unstrapping", "unstrapping to idle", "strapped", "idle", "aim1", "aim2",
    "aim_ready1", "aim_ready2", "reload1", "reload2", "force_reload1", "force_reload2", "fire1", "fire_no_reload", "fire2", "switch1",
    "switch2", "aim_queue1", "aim_queue2", "aim_ready1", "aim_ready2", "fake_get_ammo1", "fake_get_ammo2", "throw start", "", "throwing",
    "threaten",
];

fn name_of(act: u32, has_thing: bool) -> &'static str {
    if !has_thing { "no items idle" } else { NAMES.get(act as usize).copied().unwrap_or_default() }
}

unsafe extern "C" fn answer(him: *mut c_void, item: Item, what: Ask, a: u32, b: u32) -> u32 {
    (*him.cast::<Parts>()).answer_hands(item, what, a, b)
}

impl Parts {
    /// What his hands do
    pub(super) unsafe fn with_hands<T>(&self, work: impl FnOnce(&Hands, World) -> T) -> T {
        let host = CHost {
            ctx: (&raw const *self).cast_mut().cast(),
            ask: answer,
            now: now(),
            is_logged: tells_acts(),
            has_endless_ammo: self.has_endless_ammo(),
            thrown: Cell::new(0),
            bag: &raw const **self.bag,
        };
        work(self.hands, World::new(&host))
    }

    pub(crate) fn has_endless_ammo(&self) -> bool {
        g_ai_unlimited_ammo.get() != 0 && self.fighter.get(Setting::HasEndlessAmmo) != 0
    }

    unsafe fn press(&self, button: Button, on: bool) -> u32 {
        self.use_hands(button as u32, on);
        0
    }

    pub(super) unsafe fn start_fire(&self) -> u32 {
        self.press(Button::Fire, true)
    }

    /// `item`: null for what is in his hands
    unsafe fn answer_hands(&self, item: Item, what: Ask, a: u32, b: u32) -> u32 {
        let active = self.active();
        let of = if item.is_null() { active } else { item };
        let weapon = || gun(of).expect("he holds a weapon");
        let done = |(): ()| 0;
        // He has something in his hands that is no weapon, such as a detector.
        let shown = || in_hands(active).map(|hand| &*hand.state());
        let carried = || self.hands.held(item).expect("his hands know it").carried;
        let boxes = |at: u32| {
            let on_belt = self.bag.belt.len();
            let at = at as usize;
            let there = if at < on_belt { self.bag.belt.get(at) } else { self.bag.bag.get(at - on_belt) };
            let there = there.expect("there are so many");
            (there.item(), cartridges(there.item()))
        };
        match what {
            // ---- what is there ----
            Ask::IsHudItem => shown().is_some().into(),
            Ask::IsHidden => shown().is_some_and(|it| it.state == state::HIDDEN).into(),
            Ask::IsShowing => shown().is_some_and(|it| it.state == state::SHOWING).into(),
            Ask::IsPending => shown().is_some_and(|it| it.is_pending()).into(),
            Ask::PutSlotAway => self.bag.to_bag(self.bag.thing_in(carried().own_slot()), false).into(),
            Ask::PutInSlot => self.bag.to_slot(carried().own_slot(), carried(), true, false).into(),
            Ask::ActivateSlot => done(self.bag.activate(carried().own_slot(), false)),
            Ask::HideAll => done(self.bag.activate(0, false)),
            Ask::StopHiding => done(stop_hiding(active)),
            Ask::Drop => {
                if let Some(thing) = self.look_at(item).object.filter(|it| it.parent().is_some_and(|who| who.id() == self.object.id())) {
                    self.give_up(thing);
                }
                0
            }

            // ---- shooting ----
            Ask::Random => dice().rand_i_range(a as i32, b as i32) as u32,
            Ask::SetBurst => done(weapon().shoot_at_once(a as i32)),
            Ask::CouldHitFriend => self.would_hit_member().into(),
            Ask::StartFire => self.press(Button::Fire, true),
            Ask::StopFire => self.press(Button::Fire, false),

            // ---- reloading ----
            Ask::AmmoWithBoxes => weapon().ammo_left() as u32,
            Ask::Reload => self.press(Button::Reload, true),
            Ask::AmmoTypes => self.ammo_of(of).len() as u8 as u32,
            // First what hangs on the belt, then what is in the rucksack
            Ask::Boxes => (self.bag.belt.len() + self.bag.bag.len()) as u32,
            Ask::IsBoxOpen => {
                let (thing, rounds) = boxes(b);
                let is_open = rounds.as_ref().is_some_and(|rounds| rounds.left < rounds.size);
                (is_open && self.section_of(thing).c_text() == self.ammo_of(of)[a as usize].c_text()).into()
            }
            Ask::FillBox => {
                if let Some(rounds) = boxes(a).1.as_mut() {
                    rounds.left = rounds.size;
                }
                0
            }

            // ---- throwing ----
            Ask::BeginThrow => self.press(Button::Zoom, true),
            Ask::EndThrow => self.press(Button::Zoom, false),
            Ask::ThrowDistance => self.fighter.view().throw_target.get().sub(self.object.position()).magnitude().to_bits(),

            // ---- on the back ----
            Ask::CanStrap => weapon().can_be_strapped().into(),
            Ask::IsStrapped => weapon().is_strapped().into(),
            Ask::SetStrapped => done(weapon().strap(a != 0)),
            Ask::ListenToAnimation => done(xr_rs_stalker_animations_await_hands(self.animations, true)),
            Ask::StopListening => done(xr_rs_stalker_animations_await_hands(self.animations, false)),

            // ---- the log ----
            Ask::Tell => done(self.tell_plan(a, b)),
            Ask::LogAct => {
                let what = if b != 0 { "executing" } else { "initializing" };
                done(self.log(format!("DEBUG: Action [{}] {what}", name_of(a, !item.is_null()))))
            }
            _ => 0,
        }
    }

    /// `news`: a [`News`] about the act or property with this number
    unsafe fn tell_plan(&self, number: u32, news: u32) {
        if news == News::Missing as u32 {
            self.log(format!("! CProblemSolver: missing or null evaluator for property id {number}"));
        } else if news == News::NoPlan as u32 && tells_acts() {
            let act = if self.is_handling() { name_of(number & 0xffff, number >> 16 != 0xffff) } else { "<none>" };
            self.log(format!("!ERROR: there is no action sequence, which can transfer current world state to the target one. action[{act}]"));
        }
    }

    // ---- what he shall do, and what he does ----

    /// `set_goal`. `limits`: smallest and largest burst, shortest and longest pause
    pub(crate) unsafe fn handle_shots(&self, what: u32, thing: Option<Object>, limits: &[u32; 4]) {
        let weapon = thing.filter(|thing| thing.is(Kind::Weapon));
        let item = weapon.and_then(|weapon| weapon.part(Kind::InventoryItem)).map_or(null_mut(), |item| item.as_ptr());
        let is_magazined = weapon.is_some_and(|weapon| crate::items::gun::Arm::is_one_of(weapon, crate::items::states::kind::MAGAZINED));
        self.with_hands(|hands, w| hands.set_goal(what, thing.map(|thing| thing.id()), item, is_magazined, limits, w));
    }

    pub(super) unsafe fn handle_thing(&self, what: u32, thing: Option<Object>) {
        self.handle_shots(what, thing, &ANY_SHOTS);
    }

    /// `goal_reached`
    pub(super) fn has_handled(&self) -> bool {
        self.hands.steps_left() < 2
    }

    /// `is_handling_objects`
    pub(super) fn is_handling(&self) -> bool {
        self.hands.is_running()
    }

    /// `on_hands_animation_end`
    pub(super) unsafe fn hands_animation_ends(&self) {
        self.with_hands(|hands, w| hands.on_animation_end(w));
    }

    /// `weapon_strapped`, `weapon_unstrapped`
    pub(super) unsafe fn is_strapped(&self, weapon: Item, wanted: bool) -> bool {
        self.with_hands(|hands, w| hands.is_strapped(wanted, weapon, w))
    }

    /// The same for what he has in his hands. Without a weapon there is none on his back.
    pub(super) unsafe fn is_active_strapped(&self, wanted: bool) -> bool {
        let active = self.active();
        if self.look_at(active).is_weapon { self.is_strapped(active, wanted) } else { !wanted }
    }

    /// `weapon_bones`: the right hand, a finger of it and one of the left, or where the weapon hangs on his back. Any thread may ask.
    pub(super) unsafe fn hand_bones(&self) -> [i32; 3] {
        let held = self.look_at(self.active());
        let Some(weapon) = held.object.filter(|_| held.is_weapon) else { return self.hands.bones() };
        if !self.with_hands(|hands, w| hands.is_held_by_back(self.active(), w)) {
            return self.hands.bones();
        }
        let [first, second] = self.hands.strap_bones(weapon.id(), || {
            gun(self.active()).expect("a weapon").strap_bones().map(|name| models::find(self.bones(), name))
        });
        [first, second, second]
    }

    // ---- his things ----

    /// `reinit`: he has nothing.
    pub(super) unsafe fn begin_hands(&self) {
        self.fighter.set(Setting::HoldsTrigger, 0);
        self.fighter.set(Setting::MayHoldTrigger, 0);
        self.with_hands(|hands, w| hands.reset(w));
        let (config, section) = (crate::whole::config(), self.object.section());
        let own = Section::new(&config, section.c_str().unwrap_or_default());
        let bone = |line| models::find(self.bones(), own.ask_text(line, true).unwrap_or_default().as_ptr());
        self.hands.set_bones([bone(c"weapon_bone0"), bone(c"weapon_bone2"), bone(c"weapon_bone1")]);
    }

    /// `OnItemTake`, after his owner has heard of it
    pub(crate) unsafe fn gets(&self, item: Item) {
        let object = self.look_at(item).object.expect("a thing is an object");
        let arm = gun(item);
        let sort = match arm {
            Some(arm) => Some(if arm.is_magazined() { Sort::Magazined } else { Sort::Weapon }),
            None => object.is(Kind::Missile).then_some(Sort::Missile),
        };
        if let Some(sort) = sort {
            self.with_hands(|hands, w| hands.add(object.id(), Held::of(item), sort, w));
        }
        self.light(item, true);
        if is_for_npcs(item) && object.section().c_text() == self.awaited_ammo() {
            self.await_ammo(null_mut());
        }
        if let Some(arm) = arm {
            (*self.recoil.cast_mut()).begin_for_npc(arm.recoil());
        }
    }

    /// `OnItemDrop`, after his owner has heard of it
    pub(super) unsafe fn loses(&self, item: Item) {
        let object = self.look_at(item).object.expect("a thing is an object");
        if self.has_endless_ammo() && self.does_live() && !is_for_npcs(item) && object.is(Kind::WeaponAmmo) {
            self.await_ammo(item);
        }
        self.with_hands(|hands, w| hands.remove(object.id(), w));
        self.light(item, false);
    }

    /// `switch_torch`
    pub(crate) unsafe fn light(&self, item: Item, on: bool) {
        let torch = self.look_at(item).object.filter(|thing| Wearer::has(self.object, thing.id()) && self.does_live());
        if let Some(torch) = torch.and_then(HeadTorch::of) {
            torch.switch(on);
        }
    }
}
