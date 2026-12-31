//! What the steps of the player's day do: those of a frame, of an update, of a hit and of death, and what lives in them. Port of
//! `src/xrGame/Actor_order.cpp` and of `CActorCondition::UpdateCondition`. Which step comes when: [`crate::player_order`] and
//! [`crate::player_life`].

use crate::items::hand_calls::Hand;
use super::doors::{in_hands_of, touched};
use crate::mutants::beast::{harm::xr_rs_beast_harm, Beast};
use crate::vehicles::seats::Ride;
use super::whole::{FIRST_EYE, FREE_LOOK};
use super::{is_god, yes, Answer, Asking, Player, CRITICAL, DONE, REACTS_TO_SOUND};
use crate::actor_condition::{self, Costs, ASLEEP};
use crate::camera_lists::CameraWork;
use crate::engine_device::data;
use crate::frame_time::FrameTime;
use crate::game_settings::{firstPersonDeath, flags::*, psActorFlags, psCrosshair_Flags, psHUD_Flags};
use crate::graphics::settings::psDeviceFlags2;
use crate::hit::Blow;
use crate::interface::{game_windows, hud_page, map_marks, overlay};
use crate::items::bag::Carried;
use crate::items::gun::Arm;
use crate::items::on_screen::Hands;
use crate::items::owner::Owner;
use crate::items::stand::Stand;
use crate::math::Vec3;
use crate::object::{Kind, Object};
use crate::physics::walker;
use crate::player_input::action;
use crate::ragdoll::{body, support};
use crate::reactions::walking;
use crate::rules::Game;
use crate::scripts::bind::offer::{Pointer, Text};
use crate::scripts::calls::Function;
use crate::scripts::records;
use crate::scripts::{on_level, stage};
use crate::things;
use crate::view_effects::ffi::{self as views, StrengthOf};
use crate::whole::{config, everybody, game, send_hit, Deed};
use crate::{discord_of_player, player_life, player_news, player_order};
use core::ffi::c_void;
use core::ptr::null_mut;
use std::ffi::CString;

pub(super) fn clock() -> FrameTime {
    // SAFETY: the main thread has it.
    unsafe { (*data()).time }
}
/// `IsFocused`, `Level().CurrentEntity()`
fn focused() -> Option<Object> {
    Object::new(things::xr_rs_players[0].load(core::sync::atomic::Ordering::Relaxed))
}

/// The player, if the keys are theirs
pub(crate) unsafe fn controlled() -> Option<Player> {
    let player = Player::current()?;
    player.is_controlled().then_some(player)
}

impl Player {
    pub(crate) fn is_viewed(self) -> bool {
        things::viewer() == Some(self.me())
    }
    pub(crate) fn is_focused(self) -> bool {
        focused() == Some(self.me())
    }
    pub(super) unsafe fn is_controlled(self) -> bool {
        crate::things::controlled() == Some(self.me())
    }

    /// `UpdateCL`, `shedule_Update` and `Die`
    pub(super) unsafe fn does(self, deed: Deed, moment: player_order::Moment, dt: f32) {
        let asking = Asking { deed: Some(deed), dt, ..Asking::new(self) };
        let answer = |what, n, _| asking.order(what, n).unwrap_or(0);
        let all = self.0;
        player_order::plays(Game(&answer), &raw mut (*all).movement, &raw mut (*all).view, &raw mut (*all).update, moment, dt);
    }

    /// `Hit`
    pub(super) unsafe fn is_struck(self, deed: Deed) {
        let blow = deed.blow();
        let is_thrown = core::mem::take(&mut blow.is_aimed); // physics strike by poltergeist
        assert!(blow.kind < crate::hit::kind::COUNT as u32, "Unknown/unregistered hit type [{}]", blow.kind);
        let is_own = blow.who == Some(self.me()) && blow.bone == crate::hit::NO_BONE;
        let hit = player_order::Hit::new(blow.kind, blow.power, is_thrown, is_own);
        let asking = Asking { deed: Some(deed), ..Asking::new(self) };
        let answer = |what, n, _| asking.order(what, n).unwrap_or(0);
        let all = self.0;
        player_order::is_hit(
            Game(&answer), &raw mut (*all).movement, &raw mut (*all).view, &raw mut (*all).update, hit, &raw mut *(*all).voice, everybody().random(),
        );
    }

    /// There are windows, and none of them stops the player.
    fn may_move(self) -> bool {
        // SAFETY: the main thread
        game_windows::now().is_some_and(|windows| unsafe { !windows.dialogs().stops_player() })
    }

    /// The characters within reach learn how large the player is.
    unsafe fn touches_characters(self) {
        for thing in touched(self) {
            if let Some(support) = support::of(thing).as_ref() {
                walker::xr_rs_mover_keep_away(support.mover, self.mover());
            }
        }
    }

    // ---- what is in the hands and how that is drawn ----

    unsafe fn shows_weapon(self, arm: Arm) {
        let zoom = arm.zoom();
        let shows_picture = arm.has_picture();
        overlay::xr_rs_overlay_show_crosshair(!Arm::is_one_of(arm.object(), crate::items::states::kind::BINOCULARS));
        let mut flags = psHUD_Flags.get() | HUD_WEAPON_RT;
        flags = with(flags, HUD_CROSSHAIR_RT2, arm.shows_crosshair());
        flags = with(flags, HUD_DRAW_RT, !(zoom.on && shows_picture));
        psHUD_Flags.set(flags);
        if arm.is_in_use() {
            crate::engine_device::show_second_picture(arm.uses_first_sights() && self.has_first_eye() && zoom.lens > 0.005 && zoom.raised > 0.05);
        }
        let hud_fov = in_hands_of(arm.object()).map_or(0.0, |hands| hands.fov);
        if let Some(shaders) = crate::persistent::for_shaders() {
            shaders.hands = [zoom.raised, zoom.lens, hud_fov, f32::from(u8::from(crate::engine_device::draws_second_picture()))];
            shaders.hands_fov[0] = zoom.scope;
            shaders.hands_fov[1] = arm.widest_zoom();
        }
    }
    unsafe fn shows_gun(self) {
        overlay::xr_rs_overlay_show_crosshair(true);
        if let Some(shaders) = crate::persistent::for_shaders() {
            (shaders.hands, shaders.mode) = ([0.0; 4], [0.0; 4]);
        }
    }
    unsafe fn shows_no_weapon(self) {
        overlay::xr_rs_overlay_show_crosshair(psCrosshair_Flags.get() & CROSSHAIR_SHOW_ALWAYS != 0);
        if let Some(shaders) = crate::persistent::for_shaders() {
            (shaders.hands, shaders.hands_fov, shaders.mode) = ([0.0; 4], [0.0; 4], [0.0; 4]);
        }
        crate::engine_device::show_second_picture(false);
    }

    unsafe fn takes_in_hands(self) {
        if !self.looks_out() {
            return;
        }
        let item = self.bag().in_hands();
        if !item.is_there() {
            if let Some(hands) = Hands::now() {
                hands.let_go(0);
            }
        } else if let (Some(hand), Some(hands)) = (Hand::of(item.object()), Hands::now()) {
            if hand.is_hidden() { hands.let_go_of(hand.item()) } else { hands.take(hand.on_screen()) }
        }
    }

    unsafe fn bobs(self) {
        let all = self.all();
        if all.bobbing.is_null() {
            let work = CameraWork::new(super::kinds::BOBBING, 10000.0, *views::xr_rs_view_bobbing(&config()));
            all.bobbing = self.effects().add_and_keep(work);
        }
        views::xr_rs_view_walks((*all.bobbing).does(), self.movement().state(), self.is_tired(2), self.update().is_aiming());
    }

    /// Through the eyes, or from outside
    unsafe fn sees_own_death(self) {
        if firstPersonDeath.get() == 0 {
            return self.takes_camera(FREE_LOOK);
        }
        self.takes_camera(FIRST_EYE);
        self.follows_death();
        let camera = &(*data()).numbers;
        let (at, dir) = (camera.position, camera.direction);
        if let Some(follow) = views::xr_rs_view_follow_of((*self.all().death_view).does()).as_mut() {
            follow.goes_to(at, Vec3::new(dir.h(), dir.p(), 0.0));
        }
    }
    /// `initFPCam`
    pub(crate) unsafe fn follows_death(self) {
        let all = self.all();
        if all.death_view.is_null() {
            all.death_view = self.effects().add_and_keep(CameraWork::new(super::kinds::OF_USER, i32::MAX as f32, *views::xr_rs_view_follow()));
        }
    }
    /// `removeFPCam`
    pub(crate) fn follows_death_no_longer(self) {
        let all = self.all();
        if !all.death_view.is_null() {
            self.effects().remove_this(all.death_view);
            all.death_view = null_mut();
        }
    }

    // ---- a hit ----

    unsafe fn is_hit_by_explosion(self, damage: f32) {
        let length = self.voice().shocks();
        self.shock_begins(length * 1000.0, damage);
    }

    /// The scripts can change a hit or refuse it.
    unsafe fn scripts_let_hit(self, deed: Deed) -> bool {
        let blow = deed.blow();
        let face = |who: Option<Object>| who.map_or(Pointer(null_mut()), |who| who.for_scripts());
        let mut told = records::Hit::of(blow, face(blow.who).0);
        if let Some(may) = Function::find_for::<bool>(b"_G.CActor__BeforeHitCallback") {
            if !may.ask::<bool>((self.me().for_scripts(), Pointer(&raw mut told), f64::from(blow.bone))) {
                return false;
            }
        }
        told.give_back(blow);
        blow.who = crate::scripts::owners::given(told.draftsman).ok().and_then(|who| Object::new(who.cast()));
        blow.who_id = blow.who.map_or(u16::MAX, Object::id);
        blow.power = self.soften(blow.power, blow.kind);
        blow.add_wound = true;
        self.me().tell_hit(blow);
        true
    }

    /// `HitMark`: a mark on the screen, and the camera is pushed.
    unsafe fn sees_hit(self, blow: &Blow) {
        const EFFECT: i32 = super::kinds::FIRE_HIT;
        if !self.is_alive() || !self.me().is_local() || !self.is_focused() {
            return;
        }
        overlay::xr_rs_overlay_hit(&blow.dir);
        if self.effects().has_camera(EFFECT) {
            return;
        }
        let side = views::xr_rs_hit_side(&self.camera().numbers().dir, &blow.dir); // which of the eight animations
        let section = CString::new(format!("effector_fire_hit_{side}")).expect("a name without zeros");
        self.effects().add_named(EFFECT, &section, &StrengthOf::fixed((blow.power * 0.001).clamp(0.001, 1.5)));
    }

    /// `HitSector`: where the last shot came from
    unsafe fn marks_hitter(self) {
        let (who, weapon) = self.update().last_hit_by();
        let Some(who) = game().find_any(who).filter(|who| who.is(Kind::EntityAlive)) else { return };
        let is_silent = game().find_any(weapon).and_then(Arm::of).is_some_and(|arm| arm.is_silent());
        if self.is_alive() && who != self.me() && !is_silent {
            map_marks::add(c"mp_hit_sector_location", who.id());
        }
    }

    unsafe fn drops_from_hands(self, item: Carried) {
        match crate::items::missile::grenade(item.object()) {
            Some(grenade) => {
                crate::items::missile::xr_rs_grenade_is_dropped(grenade);
            }
            None => item.mark(true),
        }
    }

    /// `use_HolderEx(NULL, true)`, `inherited::Die` and the rest are asked for one after the other.
    unsafe fn ends_game(self) {
        if let Some(windows) = game_windows::now() {
            game_windows::xr_rs_game_windows_hide_dialogs(windows);
        }
        stage::xr_rs_script_start_tutorial(Text(c"game_over".as_ptr()));
    }

    // ---- what lives ----

    pub(super) fn costs(self) -> Costs {
        use crate::game_settings::{f_power_loss_bias, f_power_loss_factor, progressiveStaminaCost};
        Costs { factor: f_power_loss_factor.get(), bias: f_power_loss_bias.get(), progressive: progressiveStaminaCost.get() != 0 }
    }
    pub(crate) unsafe fn is_asleep(self) -> bool {
        Owner::has_info(self.owner(), c"actor_is_sleeping".as_ptr())
    }
    /// What [`actor_condition::who`] has to know
    pub(crate) unsafe fn life_flags(self) -> u32 {
        1 | if self.is_asleep() { ASLEEP } else { 0 }
    }

    /// `CActorCondition::UpdateCondition`
    pub(crate) unsafe fn lives(self) {
        let now = player_life::Now {
            costs: self.costs(),
            moves: self.movement().state(),
            flags: self.life_flags(),
            time: clock().global,
            god: is_god(),
            hungry_god: psActorFlags.get() & AF_GODMODE_RT != 0,
        };
        let asking = Asking::new(self);
        let answer = |what, n, m| asking.living(what, n, m).unwrap_or(0);
        player_life::update(Game(&answer), self.all().condition, self.bag(), &now);
    }

    unsafe fn is_mad(self, begins: bool) {
        const EFFECT: i32 = super::kinds::MADNESS;
        if !begins {
            return self.effects().remove(EFFECT);
        }
        let level = crate::the_level::title();
        let mut section = CString::new([b"effector_psy_health_", level.to_bytes()].concat()).expect("a name without zeros");
        if !game().has_section(&section) {
            section = c"effector_psy_health".into();
        }
        self.effects().add_named(EFFECT, &section, &StrengthOf::asked(madness, self.all().condition.cast()));
    }

    /// If the config has an effect for the end
    unsafe fn begins_end(self) -> bool {
        const EFFECT: i32 = super::kinds::DEATH;
        let section = c"actor_death_effector";
        if !game().has_section(section) {
            return false;
        }
        self.hides_weapons(u16::MAX, true);
        on_level::xr_rs_script_indicators(false);
        self.effects().add_named(EFFECT, section, &StrengthOf::default());
        on_level::xr_rs_script_input(false);
        let config = config();
        let sound = CString::new(crate::weather_config::Section::new(&config, section).text(c"snd")).unwrap_or_default();
        crate::player_voice::xr_rs_voice_ends(self.voice(), sound.as_ptr());
        let picture = self.effects().picture(EFFECT).expect("the effect of the end is a picture");
        picture.then(end_is_seen, self.all().condition.cast());
        true
    }

    /// `IsCantWalkWeight`
    pub(crate) fn cannot_walk(self) -> bool {
        const CANNOT_WALK: u16 = 1 << 7;
        let c = self.condition();
        if !is_god() {
            // SAFETY: the condition stays with the player.
            return unsafe { crate::actor_condition::xr_rs_actorcond_too_heavy(c, self.bag().weight(), self.most_walk_weight()) != 0 };
        }
        if let Some(player) = &mut c.player {
            player.actor.flags &= !CANNOT_WALK;
        }
        false
    }
    /// The sound of a thing that they use, if they are seen through
    pub(crate) unsafe fn hears_use(self, section: *const core::ffi::c_char) {
        if self.is_viewed() {
            crate::player_voice::xr_rs_voice_uses(self.voice(), &config(), section);
        }
    }
    /// What the ground does to them in a second
    pub(crate) unsafe fn ground_harm(self) -> f32 {
        let material = walker::xr_rs_mover_harmful(&*self.mover());
        crate::materials::at(material).map_or(0.0, |material| material.numbers().injurious)
    }

    /// Whether there is something in reach with that number: 0 no, 1 no living monster, 2 a monster
    unsafe fn monster_in_reach(self, n: u32, to: &core::cell::Cell<Option<Object>>) -> u32 {
        let Some(thing) = touched(self).get(n as usize).copied() else { return 0 };
        to.set(Some(thing).filter(|thing| thing.is(Kind::BaseMonster)));
        if to.get().is_some_and(|monster| crate::crews::is_alive(monster)) { 2 } else { 1 }
    }
}

fn with(flags: u32, bit: u32, on: bool) -> u32 {
    if on { flags | bit } else { flags & !bit }
}

unsafe extern "C-unwind" fn madness(condition: *const c_void) -> f32 {
    1.0 - (*condition.cast::<crate::condition::Condition>()).body.psy_health
}
unsafe extern "C-unwind" fn alcohol(condition: *const c_void) -> f32 {
    actor_condition::who(&mut *condition.cast_mut().cast(), 0).alcohol()
}
unsafe extern "C-unwind" fn end_is_seen(condition: *mut c_void) {
    player_life::xr_rs_player_ends(condition.cast());
}

impl Asking {
    pub(super) unsafe fn order(&self, what: player_order::Ask, n: u32) -> Answer {
        use player_order::Ask;
        let p = self.player;
        let all = p.all();
        let usual = || {
            let deed = self.deed.expect("something is done");
            all.me.usual(deed);
        };
        match what {
            Ask::IsAlive => return yes(p.is_alive()),
            Ask::IsViewed => return yes(p.is_viewed()),
            Ask::IsControlled => return yes(p.is_controlled()),
            Ask::IsPlayer | Ask::IsFocused => return yes(p.is_focused()),
            Ask::Rides => return yes(p.rides()),
            Ask::Options => return Some(psActorFlags.get()),

            // ---- a frame ----
            Ask::MayMove => return yes(p.may_move()),
            Ask::IsUseKeyDown => return yes(p.is_down(action::USE)),
            Ask::UpdateInventory => Owner::frame(p.owner()),
            Ask::TouchCharacters => p.touches_characters(),
            Ask::MoveWithRide => {
                let fov = p.fov();
                if let Some(ride) = p.vehicle().and_then(Ride::of) {
                    ride.frame(fov);
                }
            }
            Ask::MoveObject => usual(),
            Ask::MoveBody => body::xr_rs_body_update(p.support().cast()),
            Ask::PickUp => self.may_pick_up.set(p.pick_up()),
            Ask::PickUpNearest => p.pick_up_nearest(self.may_pick_up.get()),
            Ask::HasWeapon => {
                self.arm.set(Arm::in_hands_of(p.me()));
                return yes(self.arm.get().is_some());
            }
            Ask::MoveCamera => {
                let fov = p.fov();
                p.moves_camera(clock().delta_ms as f32 / 1000.0, fov);
            }
            Ask::MoveLegs => p.moves_legs(false),
            Ask::IsAiming => return yes(self.arm.get().is_some_and(|arm| arm.zoom().on)),
            Ask::SwayAim => {
                let spread = self.arm.get()?.spread(true, false);
                if let Some(sway) = p.effects().camera(super::kinds::AIMING) {
                    views::xr_rs_view_sway_set(sway.does(), spread);
                }
            }
            Ask::ShowHud => psHUD_Flags.set(psHUD_Flags.get() | HUD_CROSSHAIR_RT2 | HUD_DRAW_RT),
            Ask::ShowWeapon => p.shows_weapon(self.arm.get()?),
            Ask::IsAtGun => return yes(p.gun_that_stands().is_some_and(|gun| !Stand::is_zoomed(gun))),
            Ask::ShowGun => p.shows_gun(),
            Ask::ShowNoWeapon => p.shows_no_weapon(),
            Ask::TellNews => player_news::xr_rs_player_news_come(p.update()),
            Ask::Step => {
                walking::xr_rs_walker_goes(p.walker(), p.is_viewed());
            }
            Ask::BeHeard => p.me().set_in_tree(REACTS_TO_SOUND, true),
            Ask::IsShocked => return yes(p.is_shocked()),
            Ask::UpdateShock => return yes(p.shock_goes_on()),
            Ask::EndShock => p.shock_ends(),
            Ask::MoveHands => {
                let from = p.effects().seen_by_hands();
                if let Some(hands) = Hands::now() {
                    hands.update(&from);
                }
            }
            Ask::TellDiscord => discord_of_player::xr_rs_player_discord(p.condition().health, crate::the_level::title().as_ptr()),
            Ask::TellShaders => {
                let body = p.condition();
                crate::persistent::player_feels([body.health, body.body.power, body.bleeding()]);
                if psHUD_Flags.get() & HUD_DRAW == 0 {
                    if let Some(windows) = game_windows::now() {
                        hud_page::xr_rs_hud_feel_zones(windows.display());
                    }
                }
            }

            // ---- an update that is planned ----
            Ask::TakeInHands => p.takes_in_hands(),
            Ask::IsReady => return yes(p.me().is_enabled() && p.me().is_ready()),
            Ask::ForgetPrompt => p.update().set_prompt(None),
            Ask::UpdateObject => {
                let mut deed = self.deed?;
                if n != 0 {
                    deed.which = deed.which.min(100);
                }
                all.me.usual(deed);
            }
            Ask::Control => {
                let keys = all.movement.wishes();
                self.jump.set(p.checks_controls(keys, self.dt));
            }
            Ask::Turn => {
                let state = all.movement.state();
                p.turns(state, self.dt);
                p.turns_body(state, self.dt);
            }
            Ask::Go => p.goes_on(p.update().accel(), self.jump.get(), self.dt),
            Ask::AfterGoing => p.has_gone(self.dt, all.movement.wishes()),
            Ask::Animate => p.animates(),
            Ask::FeelAround => p.feels_around(p.center(), p.radius()),
            Ask::MarksGrenades => return yes(psDeviceFlags2.get() & rsFeelGrenade != 0),
            Ask::FeelGrenades => p.feels_grenades(),
            Ask::CanLookAround => return yes(p.can_look_around()),
            Ask::IsLookKeyDown => return yes(p.is_down(action::LOOK_AROUND)),
            Ask::Bob => p.bobs(),
            Ask::Breathe => p.breathe(),
            Ask::Show => {
                if !support::is_removed(p.support()) {
                    p.me().show(true);
                }
            }
            Ask::LookAhead => p.looks_ahead(),
            Ask::Wear => {
                let flags = p.life_flags();
                let dt = p.condition().passed();
                crate::items::wearing::xr_rs_wearing_work(p.bag(), p.update(), p.condition(), flags, dt);
            }
            Ask::UpdateBody => body::xr_rs_body_think(p.support().cast(), self.deed?.which.min(100)),

            // ---- a hit ----
            Ask::BeginShock => p.is_hit_by_explosion(self.deed?.blow().power),
            Ask::PlayHitSound => {
                let mut at = p.me().position();
                at.y += p.eye_height();
                p.voice().is_hit(p.me().address(), &at);
            }
            Ask::MarkHitter => p.marks_hitter(),
            Ask::ShowHit => p.sees_hit(self.deed?.blow()),
            Ask::IsGod => return yes(is_god()),
            Ask::HitGod => {
                self.deed?.blow().power = 0.0;
                usual();
            }
            Ask::ScriptLetsHit => return yes(p.scripts_let_hit(self.deed?)),
            Ask::HitBody => usual(),

            // ---- death ----
            Ask::GetOut => p.gets_out(true),
            Ask::Die => usual(),
            Ask::FirstSlot => return Some(1),
            Ask::LastSlot => return Some(p.bag().last_slot().into()),
            Ask::ActiveSlot => return Some(p.bag().active().into()),
            Ask::HasItemIn => return yes(self.slot(n).is_there()),
            Ask::IsOutfitIn => return yes(self.slot(n).is_a(Kind::Outfit)),
            Ask::DropFromHands => p.drops_from_hands(self.slot(n)),
            Ask::PutAway => {
                p.bag().to_bag(self.slot(n), false);
            }
            Ask::EmptyBelt => p.empty_belt(),
            Ask::Scream => p.voice().screams(p.me().address(), &p.me().position(), everybody().random()),
            Ask::LookFromOutside => p.sees_own_death(),
            Ask::EndGame => p.ends_game(),
        }
        DONE
    }

    unsafe fn living(&self, what: player_life::Ask, n: u32, m: u32) -> Answer {
        use player_life::Ask;
        let p = self.player;
        let influence = |which| Some(self.monster.get().and_then(|monster| monster.whole::<Beast>()).map_or(0, |beast| xr_rs_beast_harm(&*beast, which).to_bits()));
        match what {
            Ask::IsAlive => return yes(p.is_alive()),
            Ask::Lives => return yes(p.is_alive() && (p.me().is_local() || p.is_viewed())),
            Ask::Rides => return yes(p.rides()),
            Ask::IsFast => return yes(p.is_fast()),
            Ask::TimeFactor => return Some(crate::game_commands::time_factor().to_bits()),
            Ask::ShowBoosters => {
                if let Some(windows) = game_windows::now().filter(|_| p.is_viewed()) {
                    hud_page::xr_rs_hud_boosts(windows.display());
                }
            }
            Ask::IsDrunk => return yes(p.effects().has_camera(super::kinds::ALCOHOL)),
            Ask::BeDrunk if n != 0 => {
                p.effects().add_named(super::kinds::ALCOHOL, c"effector_alcohol", &StrengthOf::asked(alcohol, p.all().condition.cast()));
            }
            Ask::BeDrunk => p.effects().remove(super::kinds::ALCOHOL),
            Ask::HasLevel => return yes(!crate::the_level::title().is_empty()),
            Ask::IsMad => return yes(p.effects().picture(super::kinds::MADNESS).is_some()),
            Ask::BeMad => p.is_mad(n != 0),
            Ask::LiveOn => {
                let asleep = crate::scripts::owners::Carrier::of(p.me()).is_some_and(|me| me.has_info(c"actor_is_sleeping"));
                p.me().as_living().wears_down(asleep);
            }
            // infinity: they have none in the hands
            Ask::Weapon => {
                let bag = p.bag();
                let gun = Some(bag.in_slot(bag.active())).filter(|item| item.is_there() && item.is_a(Kind::Weapon));
                return Some(gun.map_or(f32::INFINITY, |gun| gun.thing().condition).to_bits());
            }
            Ask::BeginEnd => return yes(p.begins_end()),
            Ask::Ground => return Some(p.ground_harm().to_bits()),
            Ask::Reach => return Some(p.monster_in_reach(n, &self.monster)),
            Ask::Psy => return influence(0),
            Ask::Radiation => return influence(1),
            Ask::Fire => return influence(2),
            Ask::Suffer => {
                let up = Vec3::new(0.0, 1.0, 0.0);
                let blow = Blow { dir: up, power: f32::from_bits(m), kind: n, add_wound: true, ..Blow::NONE };
                send_hit(p.me().id(), &blow);
            }
            Ask::Tell => {
                let name = CRITICAL[n as usize - 1];
                let told = Function::find(name);
                told.unwrap_or_else(|| panic!("there is no {}", String::from_utf8_lossy(name))).call(());
            }
        }
        DONE
    }
}
