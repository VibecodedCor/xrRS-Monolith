//! What a mutant does to the player: `CControlledActor`, `CBloodsuckerAlien`, `anti_aim_ability`. What it asks of them is in [`super::person`].

use super::super::fight;
use super::super::powers::burer::BurerAsk;
use super::super::settings::Defence;
use super::*;
use crate::game_sound::item;
use crate::math::PI;
use crate::rules::Game as Rules;
use crate::shooting::item_count;
use super::super::ability::camera_turn;
use super::super::kind::{Deed as Wish, Someone};
use super::super::knows::Deed as Known;
use super::super::powers::controller::Glimpse;
use super::person::*;
use crate::interface::overlay;
use crate::hit::kind;
use crate::object::Kind as Sort;
use crate::view_effects::{ffi as view, Eyes as LentEyes, Now};

/// Numbers of the effects that only one can have at a time
pub(super) mod effect_id {
    /// `effBigMonsterHit`
    pub const BIG_HIT: u32 = 59;
    /// `effPoltergeistTeleDetectStartEffect`
    pub const NOTICED: u32 = 2048;
    /// `ECamEffectorType` from `cefNext`
    pub const HIT: u32 = 8;
    pub const PULL: u32 = 13;
    pub const DRUNK: u32 = 14;
    pub const STEP: u32 = 15;
    pub const SHAKEN: u32 = 16;
}

/// `eCEPseudoGigantStep` and so on last as long as they say, others until they are ended.
const FOREVER: f32 = f32::MAX;

/// How a mutant has the player: `CControlledActor` and `CBloodsuckerAlien`
#[derive(Default)]
pub(super) struct Hold {
    holds: Cell<bool>,
    /// His head is turned to a place.
    turns: Cell<bool>,
    to: Cell<Vec3>,
    /// So far to the side, and up or down
    is_there: Cell<[bool; 2]>,
    /// He sees with its eyes.
    lends_eyes: Cell<bool>,
    hid_cross: Cell<bool>,
}

/// `anti_aim_ability`: how the camera shakes when it defends itself
#[derive(Default)]
pub(super) struct Guard {
    defends: Cell<bool>,
    effects: RefCell<Vec<CString>>,
    /// The one that shakes it now, or 0
    effect: Cell<u32>,
}

impl Beast {
    pub(super) fn learns_defence(&self, defence: &Defence) {
        self.controls.add(part::ANTI_AIM, true, true);
        self.controls.set_defence(defence);
        // SAFETY: a name of the config
        let names = unsafe { text(defence.effects) }.to_bytes();
        let names = (0..item_count(names)).map(|i| CString::new(item(names, i, 1024)).unwrap_or_default());
        self.guard.effects.replace(names.collect());
        self.guard.defends.set(true);
    }

    pub(super) unsafe fn defends(&self, order: Order) -> bool {
        self.guard.defends.get() && self.steers(|controls| controls.does(order, 0, 0)) != 0
    }

    pub(super) unsafe fn is_defending(&self) -> bool {
        self.steers(|controls| controls.is_active(part::ANTI_AIM))
    }

    pub(super) unsafe fn fights_armed_player(&self) -> bool {
        let player = game().actor();
        game().life_of(player).is_some_and(|life| life.is_alive()) && self.knows.shown.enemy.get() == player && person().is_some_and(|person| person.has_weapon())
    }

    /// `calculate_angle`: by which he aims past it
    pub(super) unsafe fn aimed_past_by(&self) -> f32 {
        match person() {
            Some(person) if game().sees(self.me(), person.object().address(), true) => {
                fight::aims_past(head_of(person.object()), person.looks_to(), center(self.object), head_of(self.object))
            }
            _ => PI,
        }
    }

    /// `start_camera_effector`: how long that takes, in seconds
    pub(super) unsafe fn shakes_aim(&self) -> f32 {
        let name = {
            let effects = self.guard.effects.borrow();
            effects[mind::rand() as usize % effects.len()].clone()
        };
        let (effect, length) = shakes(&name);
        self.guard.effect.set(effect);
        self.with_kind(|kind, _| kind.tires_player(Rules(&|what, a, _| self.tires_player(what, a))));
        length
    }

    pub(super) unsafe fn stops_shaking(&self) {
        let effect = self.guard.effect.take();
        if person().is_some() {
            cameras().remove_camera(effect as i32);
        }
    }

    /// `CBurer::StaminaHit`
    unsafe fn tires_player(&self, what: BurerAsk, a: u32) -> u32 {
        let Some(person) = person() else { return 0 };
        match what {
            BurerAsk::IsGod => person.is_god().into(),
            BurerAsk::HasWeapon => person.has_weapon().into(),
            BurerAsk::Weight => person.weight_of_weapon().to_bits(),
            BurerAsk::Power => person.power().to_bits(),
            BurerAsk::Tire => {
                person.tires(f32::from_bits(a));
                0
            }
            BurerAsk::MayDropWeapon => person.may_lose_weapon(self).into(),
            BurerAsk::LoosenWeapon => {
                person.loosens_weapon(super::super::powers::burer::drop_velocity(person.object().direction(), f32::from_bits(a)));
                0
            }
            BurerAsk::DropWeapon => person.drops_weapon().into(),
            BurerAsk::LetGo => {
                person.lets_go_of_weapon();
                0
            }
        }
    }
}

/// Where somebody sees from whose eyes are lent to the player
unsafe extern "C-unwind" fn sees_from(who: *const c_void, head: &mut Vec3, dir: &mut Vec3, speed: &mut f32) {
    let beast = Beast::of(who.cast_mut());
    *head = head_of(beast.object);
    *dir = beast.object.direction();
    *speed = (*beast.present.get()).speed.get();
}

impl Beast {
    // ---- it holds him

    /// `reinit`: it has nobody then.
    unsafe fn holds_nobody(&self) {
        self.hold.holds.set(false);
        self.hold.is_there.set([false; 2]);
        self.hold.lends_eyes.set(false);
        self.hold.hid_cross.set(false);
    }

    unsafe fn holds_player(&self, turns: bool) {
        if let Some(person) = person() {
            person.is_taken(true);
        }
        self.hold.holds.set(true);
        self.hold.turns.set(turns);
    }

    unsafe fn lets_go_of_player(&self) {
        if let Some(person) = person() {
            person.is_taken(false);
        }
        self.hold.holds.set(false);
        self.hold.is_there.set([false; 2]);
    }

    /// `CControlledActor::frame_update`: he turns his head to it.
    pub(super) unsafe fn turns_player(&self) {
        const LEFT: u32 = 0;
        const RIGHT: u32 = 1;
        const UP: u32 = 2;
        const DOWN: u32 = 3;
        let hold = &self.hold;
        if !hold.holds.get() || !hold.turns.get() {
            return;
        }
        let Some(person) = person() else { return };
        let [place, dir, _] = person.camera();
        let turn = camera_turn(place, dir, hold.to.get(), self.thing.now().1);
        let moves = |way: u32, by: f32| person.camera_turns(way, by);
        let [mut to_side, mut upright] = hold.is_there.get();
        if turn.yaw_there != 0 {
            to_side = true;
        } else {
            moves(if turn.to_left != 0 { LEFT } else { RIGHT }, turn.yaw);
        }
        if turn.pitch_there != 0 {
            upright = true;
        } else {
            moves(if turn.down != 0 { DOWN } else { UP }, turn.pitch);
        }
        hold.is_there.set([to_side, upright]);
    }

    /// Has the player its eyes?
    pub(super) fn lends_eyes(&self) -> bool {
        self.hold.lends_eyes.get()
    }

    /// `CBloodsuckerAlien`: a script has the player see with its eyes.
    pub(crate) unsafe fn lend_eyes(&self, on: bool) {
        let hold = &self.hold;
        if hold.lends_eyes.get() == on {
            return;
        }
        let id = self.me().addr() as u32;
        let hides_weapon = |on| {
            if let Some(person) = person() {
                person.hides_weapon(on);
            }
        };
        if on {
            self.holds_player(false);
            if self.knows.shown.enemy.get().is_null() {
                self.learns(Known::NoteEnemy, game().actor());
            }
            hides_weapon(true);
            hold.hid_cross.set(shows_cross(false));
            if let Some(sucker) = self.kind().and_then(Kind::sucker) {
                changes_picture(id, FOREVER, &sucker.settings.get().vampire_effect.picture(), view::xr_rs_look_pulse());
            }
            let eyes = LentEyes { of: sees_from, who: self.ctx() };
            moves_camera(id, FOREVER, view::xr_rs_view_alien(&eyes, &Now::of_frame()));
        } else {
            self.lets_go_of_player();
            hides_weapon(false);
            if hold.hid_cross.get() {
                shows_cross(true);
            }
            cameras().remove_camera(id as i32);
            cameras().remove_picture(id as i32);
        }
        hold.lends_eyes.set(on);
        self.hides(on);
    }

    /// `manual_activate`: nobody sees it.
    pub(crate) unsafe fn hides(&self, on: bool) {
        self.common.is_invisible.set(on);
        self.object.show(!on);
    }

    // ---- what kinds ask about him

    pub(super) unsafe fn is_leaping(&self, who: Who) -> bool {
        person().is_some_and(|person| who == person.object().address().cast_const() && person.is_leaping())
    }

    /// The mind of the player notices an aura.
    unsafe fn shows_aura(&self, on: bool) {
        const TIME: u32 = 5000;
        let now = game().now();
        if on {
            self.aura.set(changes_picture(0, FOREVER, &self.aura_look.get(), view::xr_rs_look_aura(TIME, now)));
        } else if let Some(effect) = self.aura.replace(null_mut()).as_mut() {
            view::xr_rs_look_fade_out(effect, now); // The camera frees it then.
        }
    }

    pub(super) unsafe fn loads_aura(&self, section: &CStr) {
        self.thing.with_section_of_game(section, |section| {
            let mut look = Look::default();
            crate::view_effects::parts::read_effect(section, &mut look);
            self.aura_look.set(look);
        });
    }

    /// What only its kind does to the player. None if that is about something else
    pub(super) unsafe fn does_to_player(&self, what: Wish, a: u32, who: Who, data: *const c_void, place: &Vec3) -> Option<u32> {
        let game = game();
        let number = f32::from_bits(a);
        let enemy = self.knows.shown.enemy.get();
        let is_player = !enemy.is_null() && enemy == game.actor();
        Some(match what {
            Wish::IsPlayerLeaping => self.is_leaping(who).into(),
            Wish::PlayerDistance => {
                played().map_or(-1.0, |player| player.position().distance_to(self.place())).to_bits()
            }
            Wish::TellActor => {
                let player = person()?.object();
                *data.cast_mut().cast() = Someone { who: player.address(), place: player.position() };
                0
            }

            // Giants
            Wish::Shake => {
                let how = self.kind()?.giant()?.settings.get();
                let step = view::xr_rs_view_step(how.step_time, how.step_amplitude, how.step_periods, number);
                moves_camera(effect_id::STEP, how.step_time, step);
                0
            }

            // Poltergeists
            Wish::TellSeen => {
                person()?.noted_by(self.object.id(), number);
                0
            }
            Wish::StartEffect => {
                let ghost = self.kind()?.ghost()?;
                tints(effect_id::NOTICED, ghost.settings.get().effect_name, Power::Asked(seen, (&raw const *ghost).cast()))
            }
            Wish::EndEffect => {
                tints_no_more(a);
                0
            }
            Wish::Burn => {
                let blow = crate::hit::Blow { kind: kind::BURN, ..self.blow_of(*place, number) };
                crate::whole::send_hit(person()?.object().id(), &blow);
                0
            }

            // Bloodsuckers
            Wish::MayGrab => (is_player && !self.hold.holds.get() && !person()?.is_held()).into(),
            Wish::PlayerTurns => self.hold.is_there.get().contains(&false).into(),
            Wish::DarkenScreen => {
                const TIME: f32 = 6.0;
                let drink = view::xr_rs_view_drink(TIME, &head_of(self.object), &head_of(person()?.object()), &Now::of_frame());
                moves_camera(effect_id::DRUNK, TIME, drink);
                let look = self.kind()?.sucker()?.settings.get().vampire_effect.picture();
                changes_picture(effect_id::HIT, TIME, &look, view::xr_rs_look_drink(TIME));
                0
            }
            Wish::HoldPlayer => {
                if a != 0 {
                    self.holds_player(true);
                }
                self.hold.to.set(head_of(self.object)); // The player looks at it.
                0
            }
            Wish::LetGoOfPlayer => {
                let is_pulled = self.common.is_a(super::super::states::kinds::Whole::Controller);
                if is_pulled {
                    overlay::show(true);
                }
                if self.hold.holds.get() {
                    self.lets_go_of_player();
                }
                if is_pulled {
                    cameras().remove_camera(effect_id::PULL as i32);
                }
                0
            }
            Wish::ShowHands => {
                overlay::show(a != 0);
                person()?.hides_weapon(a == 0);
                0
            }
            Wish::LetInventory => {
                person()?.may_open_bag(a != 0);
                0
            }

            // Controllers
            Wish::IsPlayerPulled => cameras().has_camera(effect_id::PULL as i32).into(),
            Wish::MayPullPlayer => (self.life().is_alive() && person().is_some_and(|person| self.takes_for_enemy(person.object().address()))).into(),
            Wish::SeizePlayer => {
                overlay::show(false);
                self.holds_player(false);
                let glimpse = &mut *data.cast_mut().cast::<Glimpse>();
                glimpse.from = person()?.camera()[0];
                glimpse.to = self.eyes();
                0
            }
            Wish::PullPlayer => {
                const NEAR: f32 = 10.0;
                let pull = &*data.cast::<Glimpse>();
                let fov = crate::game_settings::g_fov.get();
                moves_camera(effect_id::PULL, FOREVER, view::xr_rs_view_pull(&pull.from, &pull.to, pull.time, fov, NEAR, &Now::of_frame()));
                0
            }
            Wish::PushPlayer => {
                const FORCE: f32 = 530.0;
                person()?.is_pushed(place, FORCE);
                0
            }
            Wish::HideWeapon => {
                person()?.hides_weapon(a != 0);
                0
            }
            Wish::HurtPlayer => {
                self.hurts_mind(person()?.object(), number);
                0
            }

            // Psy dogs
            Wish::LoadAura => {
                self.loads_aura(text(data.cast()));
                0
            }
            Wish::ShowAura => {
                self.shows_aura(a != 0);
                0
            }
            Wish::IsPhantomSeen => person()?.sees_phantom().into(),
            Wish::ScarePlayer => {
                if is_player {
                    shows(&*data.cast(), 1.0);
                }
                0
            }
            _ => return None,
        })
    }

    /// A giant stomps, and the player stands near.
    pub(super) unsafe fn stomps_player(&self, power: f32) {
        const MASS: f32 = 80.0;
        let (Some(giant), Some(player), Some(person)) = (self.kind().and_then(Kind::giant), Object::new(self.knows.shown.enemy.get().cast_mut()), person()) else { return };
        let how = giant.settings.get();
        shows(&how.effect, power);
        // He looks somewhere else.
        for ways in [[1, 0], [2, 3]] {
            let random = game().random();
            // MSVC works out what a call is given from the right.
            let by = random.rand_f_max(0.3 * power);
            let way = ways[if random.rand_i_range(0, 2) != 0 { 0 } else { 1 }];
            person.camera_turns(way, by);
        }
        person.staggers(how.kick_slow_down);
        let up = Vec3::new(0.0, 1.0, 0.0);
        let blow = crate::hit::Blow {
            bone: senses::root_of(player),
            impulse: MASS * person.mass(),
            kind: kind::STRIKE,
            ..self.blow_of(up, power)
        };
        crate::whole::send_hit(player.id(), &blow);
    }

    /// How the player who is its enemy moves: `EStomped`
    pub(super) unsafe fn enemy_on_foot(&self) -> u32 {
        const IS_ENEMY: u32 = 1;
        let is_player = Object::new(self.knows.shown.enemy.get().cast_mut()).is_some_and(|enemy| enemy.is(Sort::Actor));
        if is_player { IS_ENEMY | person().map_or(0, |person| person.moves()) << 1 } else { 0 }
    }

    /// Where a controller looks from
    unsafe fn eyes(&self) -> Vec3 {
        let model = bones(self.object);
        let bone = [c"eye_left", c"eye_right", c"bip01_head"].into_iter().map(|name| if model.is_null() { u16::MAX } else { models::find(model, name.as_ptr()) }).find(|&bone| bone != u16::MAX);
        match bone {
            Some(bone) => bone_place(self.object, model, bone).c,
            None => self.place().add(Vec3::new(0.0, 1.4, 0.0)),
        }
    }

    /// `reinit` of a bloodsucker and a controller
    pub(super) unsafe fn readies_body(&self) {
        self.holds_nobody();
        if self.common.is_a(super::super::states::kinds::Whole::Bloodsucker) {
            self.usual_look.replace(self.object.visual_name().c_str().unwrap_or_default().to_owned());
        }
    }

    /// It has gone, or will. The player keeps nothing of it.
    pub(super) unsafe fn drops_player(&self) {
        let has_player = person().is_some();
        self.happens(super::super::kind::Event::LosesPlayer, has_player.into(), 0);
    }
}

/// `get_post_process_factor` of a poltergeist
unsafe extern "C-unwind" fn seen(ghost: *const c_void) -> f32 {
    super::super::powers::ghost::xr_rs_mutant_ghost_seen(&*ghost.cast())
}
