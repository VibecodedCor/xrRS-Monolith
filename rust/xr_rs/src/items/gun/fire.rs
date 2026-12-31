//! Shots of a weapon: bullets, rockets, what is seen and heard of them, and what they do to the weapon.
//! From `WeaponFire.cpp`, `WeaponDispersion.cpp`, `WeaponRockets.cpp`, `ShootingObject.cpp` and `RocketLauncher.cpp`.

use super::{copy, doors, now, Arm};
use crate::area::{self, target};
use crate::bullet::random_dir;
use crate::bullet_list::Shot;
use crate::math::crt::rand;
use crate::engine_device::data;
use crate::game_object::wants_to_go;
use crate::game_server::events::ev;
use crate::game_settings::{f_weapon_deterioration, g_SingleGameDifficulty, g_decouple_horz_recoil, g_launcher_dynamic_range_zoom, mt_UpdateWeaponSounds};
use crate::graphics::hands as models;
use crate::graphics::settings::{sil_glow_max_temp, sil_glow_shot_temp};
use crate::bullet::Force;
use crate::items::addons::{LAUNCHER as LAUNCHER_ADDON, SILENCER};
use crate::items::flash::{at, LAUNCHER, MUZZLE};
use crate::items::hand_calls::At;
use crate::items::launcher::{self, rocket_of, LauncherKept, NO_ROCKET};
use crate::items::magazine::Cartridge;
use crate::grass::xr_rs_grass_shot;
use crate::graphics::settings::ps_ssfx_int_grass_params_2;
use crate::scripts::bind::offer::Text;
use crate::scripts::listeners::Event;
use crate::items::motions::{self, Act as Motion};
use crate::items::states::{kind, state};
use crate::math::{Matrix, Vec3};
use crate::object::{Kind as Part, Object};
use crate::scripts::ask;
use crate::shooting::shell_seen;
use crate::shots::shoot;
use crate::weapon::{condition_change, launch, misfire_chance, owner_adds_spread, wear, weapon_spread, Misfire, Recoil, RecoilShot, WeaponSpread};
use crate::weather_config::Section;
use crate::whole::everybody;
use core::ffi::CStr;
use core::ptr::null;

/// `CCartridge::cfTracer` and `cfRicochet`
pub const TRACER: u8 = 1;
/// `ALife::eHitTypeFireWound`
const FIRE_WOUND: u32 = 8;

impl Arm {
    // ---- how well it shoots ----

    pub(super) fn condition(self) -> f32 {
        unsafe { (*self.item()).thing.condition }
    }

    /// `GetBaseDispersion`
    pub(super) fn own_spread(self, cartridge: f32) -> f32 {
        let (n, condition) = (self.numbers(), self.condition());
        weapon_spread(&WeaponSpread { base: n.spread, silencer: n.silencer_now.spread, cartridge, worn_out: n.spread_by_wear, condition })
    }

    /// `GetFireDispersion`
    pub(super) fn spread_with(self, cartridge: f32, crosshair: bool) -> f32 {
        let own = self.own_spread(cartridge);
        if self.is(kind::MAGAZINED) && !owner_adds_spread(crosshair, self.numbers().steady_shots, self.states().shots) {
            return own;
        }
        let owner = self.owner().filter(|owner| owner.is(Part::InventoryOwner));
        own + owner.map_or(0.0, |owner| doors::spread_of(owner))
    }

    pub(crate) fn spread(self, with_cartridge: bool, crosshair: bool) -> f32 {
        if !with_cartridge {
            return self.spread_with(1.0, crosshair);
        }
        if let Some(round) = self.ammo().rounds.last() {
            self.gun().cartridge_spread = round.numbers.spread;
        }
        self.spread_with(self.gun().cartridge_spread, crosshair)
    }

    /// `GetConditionMisfireProbability`
    pub(super) fn jam_chance(self) -> f32 {
        let n = self.numbers();
        let own = misfire_chance(&Misfire {
            condition: self.condition(),
            start: n.jams_from,
            end: n.jams_to,
            start_chance: n.jam_chance,
            end_chance: n.worst_jam_chance,
        });
        let owner = self.owner();
        let chance = if self.player().is_some() { own } else { self.jam_chance_of_script(owner, own) };
        crate::math::scalar::clamp(chance, 0.0, 1.0)
    }

    fn jam_chance_of_script(self, owner: Option<Object>, own: f32) -> f32 {
        let with = unsafe { (self.object().for_scripts(), owner.map(|owner| owner.for_scripts()), own) };
        unsafe { ask::ask(c"xr_weapon_jam.GetConditionMisfireProbability", with) }.unwrap_or(own)
    }

    /// `SRecoil::Shot`
    pub(crate) fn recoils(self, recoil: &mut Recoil) {
        let n = self.numbers();
        let (silencer, scope, launcher) = (&n.silencer_now, &n.scope_now, &n.launcher_now);
        let shot = RecoilShot {
            kick: [silencer.addon.recoil, scope.recoil, launcher.recoil, self.ammo().rounds.last().map_or(1.0, |round| round.numbers.recoil)],
            growth: [silencer.addon.recoil_more, scope.recoil_more, launcher.recoil_more],
            shots: if self.is(kind::MAGAZINED) { self.states().shots } else { 0 },
            single: (self.fire_mode() == 1).into(),
        };
        recoil.shot(&shot, g_decouple_horz_recoil.get() != 0);
    }

    /// `SetFireMode`: by its number
    pub(super) fn set_mode(self, mode: i32) {
        let states = self.states();
        states.mode = if mode as u32 as usize >= self.gun().modes.len() { 0 } else { mode };
        states.queue = self.fire_mode();
    }

    /// `GetCurrentFireMode`: how many shots for one pull
    pub(super) fn fire_mode(self) -> i32 {
        const ONE: u32 = kind::PISTOL;
        let states = self.states();
        if self.is(ONE) || !states.has_modes {
            return 1;
        }
        self.gun().modes.get(states.mode as usize).copied().unwrap_or(1).into()
    }

    // ---- a bullet ----

    /// `FireTrace`
    pub(super) fn fire(self, from: Vec3, dir: Vec3) {
        let object = self.object();
        let mut round = *self.ammo().rounds.last().expect("there is a cartridge to fire");
        let n = self.numbers();
        if !n.tracers {
            round.flags &= !TRACER;
        }
        if n.tracer_color != u8::MAX {
            round.numbers.color = n.tracer_color;
        }
        let worn = {
            let first = n.wear;
            let next = if self.is(kind::MAGAZINED) { n.wear_in_queue } else { n.wear };
            let shots = if self.is(kind::MAGAZINED) { self.states().shots } else { 1 };
            wear(first, next, shots, f_weapon_deterioration.get())
        };
        unsafe { (*self.item()).thing.wear(condition_change(worn, round.numbers.wear, n.silencer_now.wear)) };

        let spread = self.spread(true, false);
        for _ in 0..round.numbers.pellets {
            self.fire_bullet(from, dir, spread, &round);
        }
        let shot_from = self.gun().shot_from;
        self.puff(&copy(&self.gun().names.shot), shot_from);
        if self.numbers().has_light {
            let n = self.numbers();
            self.gun().flash.lights_up(&mut n.light, now(), everybody().random());
        }
        let bends = ps_ssfx_int_grass_params_2.get();
        unsafe { xr_rs_grass_shot(object.id(), &from.mad(dir, 1.5), &dir, 3.0, 20.0, bends[2], bends[3]) };
        self.gun().head.pellets = round.numbers.pellets;
        self.ammo().fired();
    }

    /// `FireBullet`
    fn fire_bullet(self, from: Vec3, dir: Vec3, spread: f32, round: &Cartridge) {
        let n = self.numbers();
        let dice = if spread / 3.0 == 0.0 { 0 } else { rand() };
        let dir = random_dir(dir, spread, unsafe { &mut *everybody().random_unlocked() }, dice);
        self.gun().shot_from = from;
        let difficulty = if self.player().is_some() { g_SingleGameDifficulty.get() as usize } else { 3 };
        let by = &n.silencer_now;
        let force = Force { power: n.power[difficulty] * by.power, impulse: n.impulse * by.impulse };
        self.send_shot(from, dir, n.bullet_speed * by.bullet_speed, force, FIRE_WOUND, n.air_resistance, self.ammo().head.loaded, round);
        let heat = &mut self.gun().head.heat;
        *heat = (*heat + sil_glow_shot_temp.get()).min(sil_glow_max_temp.get());
    }

    /// `xr_rs_fire`
    #[allow(clippy::too_many_arguments)]
    pub(super) fn send_shot(self, pos: Vec3, dir: Vec3, speed: f32, force: Force, hit_type: u32, air_resistance: f32, number: i32, round: &Cartridge) {
        let owner = self.owner().expect("somebody shoots");
        let mut shot = Shot {
            pos,
            dir,
            speed,
            force,
            distance: self.numbers().distance,
            air_resistance,
            hit_type,
            number,
            id: 0,
            frame: 0,
            time: 0,
            parent: owner.id(),
            weapon: self.object().id(),
            material: round.material,
            cartridge_flags: round.flags,
            one_tracer_in_five: round.one_tracer_in_five != 0,
            sends_hit: true,
            aimed: false,
            is_silenced: false,
            shows_silenced: false,
            section: round.section,
            numbers: &round.numbers,
        };
        unsafe { shoot(&mut shot) };
    }

    /// `OnShot`: all of it but the bullet
    pub(super) fn shot_is_seen(self) {
        let object = self.object();
        let sound = self.gun().shot_sound.clone();
        unsafe { motions::sounds_shot(self.hand(), sound.as_ptr(), self.states().shots == 1, self.is(kind::AUTO_SHOTGUN)) };
        self.owner_shoots(true);
        motions::play(self.hand(), Motion::Shoot);
        self.show_belt(false);
        self.drops_shell();
        self.flares(MUZZLE);
        self.turn_particles();
        // A silencer that a script puts on smokes from its own end.
        let own_end = self.addons().now.hides_silencer && self.fit().takes(SILENCER) && self.has(SILENCER);
        let points = self.points();
        let end = if own_end { points.silencer } else { points.muzzle };
        self.puff(&copy(&self.gun().names.smoke_now), end);
        if let Some(owner) = self.owner() {
            let kind = Text(self.kind_name(false, self.ammo().head.kind));
            let loaded = f64::from(self.ammo().head.loaded);
            unsafe { owner.tell(Event::Fired, (owner.for_scripts(), object.for_scripts(), loaded, 0.0, kind, 0.0)) };
        }
        self.kicks();
    }

    /// `AddHUDShootingEffect`: the weapon itself moves back in the hands.
    fn kicks(self) {
        if self.state().state == state::HIDDEN || self.player().is_none() {
            return;
        }
        let item = unsafe { self.on_screen().as_ref() };
        self.state().kick(item.map(|item| &item.measures), |most| everybody().random().rand_f_range(-most, most));
    }

    // ---- particles and light ----

    /// `OnShellDrop`
    fn drops_shell(self) {
        let (speed, from) = (self.object().speed(), self.points().shells);
        let in_view = self.is_in_view();
        let mut name = copy(&self.gun().names.shells);
        if in_view {
            if let Some(own) = unsafe { self.on_screen().as_ref() }.filter(|item| item.has_shells) {
                name = own.shells.clone().unwrap_or_default();
            }
        }
        let camera = unsafe { (*data()).numbers.position };
        if !name.is_empty() && shell_seen(&camera, &from) {
            self.gun().flash.puff(&name, &at(&self.points().particles, from), Some(&speed), in_view, true);
        }
    }

    fn puff(self, name: &CStr, from: Vec3) {
        if !name.is_empty() {
            let place = at(&self.points().particles, from);
            self.gun().flash.puff(name, &place, None, self.is_in_view(), true);
        }
    }

    /// `StartFlameParticles` and `StartFlameParticles2`
    pub(super) fn flares(self, which: u32) {
        let names = &self.gun().names;
        let name = copy(if which == LAUNCHER { &names.launcher_flame } else { &names.flame_now });
        if !name.is_empty() {
            let place = self.flame_place(which);
            self.gun().flash.flares(which, &name, &place, self.is_in_view(), true);
        }
    }

    fn flame_place(self, which: u32) -> Matrix {
        let from = if which == LAUNCHER { self.points().muzzle_2 } else { self.muzzle() };
        at(&self.points().particles, from)
    }

    /// `StopFlameParticles`
    pub(super) fn flame_goes(self) {
        if self.gun().names.flame_now.is_some() {
            self.gun().flash.flame_goes(MUZZLE);
        }
    }

    /// In a frame
    pub(super) fn lights_and_flames(self) {
        let passed = unsafe { (*data()).time.delta };
        self.gun().flash.fades(&mut self.numbers().light, passed);
        for which in [MUZZLE, LAUNCHER] {
            if self.gun().flash.burns(which) && (which == LAUNCHER || self.gun().names.flame_now.is_some()) {
                let place = self.flame_place(which);
                self.gun().flash.move_flame(which, &place);
            }
        }
    }

    pub(super) fn show_light(self) {
        if self.gun().flash.shines(&self.numbers().light) {
            let from = self.muzzle();
            self.gun().flash.show_light(&self.numbers().light, &from);
        }
    }

    /// When it leaves the level
    pub(super) fn goes_out(self) {
        self.flame_goes();
        let flash = &mut self.gun().flash;
        flash.flame_goes(LAUNCHER);
        flash.goes_dark();
        flash.drop_light();
    }

    /// `ForceUpdateFireParticles`: they go where the bullet does.
    pub(super) fn turn_particles(self) {
        if self.is_in_view() {
            return;
        }
        let Some(owner) = self.owner() else { return };
        let (_, ahead) = self.aim_of(owner);
        let side = Vec3::new(0.0, 1.0, 0.0).cross(ahead);
        self.gun().points.particles = Matrix::from_axes(side, ahead.cross(side), ahead, self.object().position());
    }

    /// `g_fireParams`: from where to where who has it shoots
    pub(super) fn aim_of(self, owner: Object) -> (Vec3, Vec3) {
        doors::aim_of(owner)
    }

    /// `HUD_VisualBulletUpdate`
    pub(super) fn show_belt(self, all: bool) {
        if !self.numbers().has_belt || !self.is_in_view() {
            return;
        }
        let (gun, hands) = (self.gun(), self.hands());
        let item = unsafe { &*self.on_screen() };
        for (i, name) in gun.belt.iter().enumerate() {
            let shown = crate::gunplay::belt_shows(i as i32, gun.belt_hidden, gun.belt.len() as i32, all);
            item.show(hands, name, shown, true);
        }
    }

    // ---- sounds ----

    /// `UpdateSounds`: they go along with the barrel, on another thread if the player wants that.
    pub(super) fn move_sounds(self) {
        let frame = now();
        let before = core::mem::replace(&mut self.gun().sound_frame, frame);
        if before == frame {
            return;
        }
        let place = self.points().muzzle;
        let later = self.is(kind::MAGAZINED) && before != 0 && mt_UpdateWeaponSounds.get() != 0 && doors::is_loaded();
        if later {
            self.moves_sounds_later();
        } else {
            self.sounds_are_at(place);
        }
    }

    pub(super) fn sounds_are_at(self, place: Vec3) {
        crate::game_sound::ffi::xr_rs_hand_sounds_move_all(unsafe { &mut *self.hand().it().sounds }, &place);
    }

    /// `PlaySound` of the sounds in the hands
    pub(super) fn play_at(self, name: &CStr, place: Vec3, who: Object, in_hand: bool) {
        use crate::game_sound::calls::Who;
        use crate::game_sound::ffi::{xr_rs_hand_sounds_play, Heard};
        let heard = Heard { place, who: Who(who.address().cast()), in_hand, looped: false, index: u8::MAX, volume: 1.0, pitch: 1.0, delay: 1.0 };
        unsafe { xr_rs_hand_sounds_play(&mut *self.hand().it().sounds, name.as_ptr(), &heard) };
    }

    // ---- rockets ----

    pub(super) fn rockets<'a>(self) -> &'a mut LauncherKept {
        self.gun().launcher.as_mut().expect("a weapon that shoots rockets")
    }

    fn rocket(self) -> Option<Object> {
        Object::new(self.rockets().last() as *mut _)
    }

    /// `CWeaponMagazined::OnEvent`
    pub(super) unsafe fn rocket_event(self, event: u16, id: u16) {
        if event == ev::TAKE {
            return launcher::attach(self.rockets(), self.object(), id);
        }
        // One that was taken out has left already. Now it can be destroyed.
        if self.is(kind::SSRS) && self.rockets().is_stripped(id) {
            if let Some(rocket) = self.me().find(id) {
                self.me().hold(rocket, false, true);
            }
            return;
        }
        let flies = event == ev::LAUNCH_ROCKET;
        launcher::detach(self.rockets(), id, flies);
        if flies {
            if self.is(kind::LAUNCHER) {
                self.does().launched();
            }
            self.show_rocket();
        }
    }

    /// `MakeRockets`, when it comes into the level
    pub(super) fn make_rockets(self) {
        self.show_rocket();
        let loaded = self.ammo().head.loaded;
        if self.is(kind::SSRS) {
            self.sync_rockets();
        } else if self.is(kind::RPG7 | kind::RG6) && loaded != 0 && self.rocket().is_none() {
            self.spawn_rockets(0, loaded as u32);
        }
    }

    pub(super) fn spawn_rockets(self, ammo: u8, count: u32) {
        if self.is(kind::RPG7) {
            let name = copy(&self.gun().names.rocket);
            return self.make_rocket(&name);
        }
        let ammo = unsafe { CStr::from_ptr(self.kind_name(false, ammo)) };
        self.make_rockets_for(ammo, count);
    }

    fn make_rocket(self, section: &CStr) {
        unsafe { launcher::spawn(self.object(), section) };
    }

    /// `SpawnRocketFor`: those of this ammunition, if it has one
    pub(super) fn make_rockets_for(self, ammo: &CStr, count: u32) {
        let config = self.config();
        if let Some(rocket) = rocket_of(&Section::new(&config, ammo), true) {
            (0..count).for_each(|_| self.make_rocket(rocket));
        }
    }

    pub(super) fn unload_rockets(self) {
        while self.rockets().launcher.count > 0 {
            let id = self.rocket().expect("a rocket in the launcher").id();
            unsafe { self.object().send_event(ev::REJECT, |p| p.w_u16(id).expect("room for an id")) };
            self.rockets().drop_last();
        }
    }

    /// `ShowRocket`, of an RPG7
    pub(super) fn show_rocket(self) {
        if !self.is(kind::RPG7) {
            return;
        }
        let loaded = self.ammo().head.loaded != 0;
        self.show_grenade(loaded || self.state().state == state::RELOAD);
        unsafe {
            let model = self.me().model();
            if !model.is_null() {
                models::show(model, models::find(model, c"grenade".as_ptr()), loaded, true);
            }
        }
    }

    /// `UpdateGrenadeVisibility`, in the hands
    pub(super) fn show_grenade(self, shown: bool) {
        if self.is_in_view() {
            unsafe { &*self.on_screen() }.show(self.hands(), c"grenade", shown, true);
        }
    }

    /// `LaunchGrenade`, of all but an SSRS
    pub(super) fn launch_grenade(self) {
        let under_barrel = self.is(kind::LAUNCHER);
        if under_barrel {
            if self.rockets().launcher.count == 0 {
                return;
            }
            assert!(self.states().launcher, "the launcher is in use");
        }
        let barrel = if under_barrel { self.points().muzzle_2 } else { self.points().muzzle };
        let (mut from, mut dir) = (barrel, self.points().dir);
        if let Some(owner) = self.owner().filter(|owner| owner.is(Part::Entity)) {
            if !self.is(kind::RPG7) {
                self.owner_is_armed();
            }
            (from, dir) = self.aim_of(owner);
            if self.is(kind::RPG7) && self.is_in_view() {
                // Out of the barrel to where the player looks
                let range = self.hand().it().pick.hit;
                (from, dir) = (barrel, dir.mul(range).add(barrel).sub(barrel).normalize_safe());
            }
        }
        if under_barrel {
            from = self.points().muzzle_2;
        }
        let ammo = if self.is(kind::RPG7) { null() } else { self.kind_name(false, self.ammo().head.kind) };
        self.launch(from, dir, unsafe { ammo.as_ref() }.map(|ammo| unsafe { CStr::from_ptr(ammo) }));
        if under_barrel {
            if !self.object().is_local() {
                return;
            }
            self.ammo().fired();
        }
        self.tell_launched();
        if self.is(kind::RG6) {
            self.rockets().drop_last();
        }
    }

    /// `Shoot`: the next rocket flies. `ammo`: what may give it a speed of its own. With that it also falls onto what the player zooms in on.
    fn launch(self, from: Vec3, dir: Vec3, ammo: Option<&CStr>) {
        let (object, owner) = (self.object(), self.owner().expect("somebody shoots"));
        let mut speed = self.rockets().launcher.speed;
        let mut range = None;
        if let Some(ammo) = ammo {
            let config = self.config();
            speed = self.rockets().speed(&Section::new(&config, ammo));
            if self.numbers().zoom.on && self.player().is_some() && g_launcher_dynamic_range_zoom.get() != 0 {
                range = area::pick(from, dir, 300.0, target::STATIC, &[object.address(), owner.address()]).map(|found| found.range);
            }
        }
        let gravity = range.map_or(0.0, |_| unsafe { crate::physics::hands::gravity() });
        let way = launch(from, dir, speed, range, gravity);
        unsafe { launcher::fire(self.rockets(), &way.place, way.velocity, owner.id()) };
    }

    /// `TellLaunched`
    fn tell_launched(self) {
        unsafe { launcher::tell(self.rockets(), self.object()) };
    }

    // ---- an SSRS: one rocket for each cartridge, from its own ammunition ----

    fn log_unknown(self) {
        while let Some(ammo) = self.rockets().unknown() {
            crate::configs::log(&[b"! CWeaponSSRS ammo [", ammo.to_bytes(), b"] has no fake_grenade_name, its rounds get no rocket"].concat());
        }
    }

    /// `SyncRockets`: waits while rockets are still on their way.
    pub(super) fn sync_rockets(self) {
        let config = self.config();
        let goes_on = self.rockets().begin(&config, self.ammo());
        self.log_unknown();
        if !goes_on {
            return;
        }
        // One that is destroyed leaves the weapon first.
        while let Some(rocket) = Object::new(self.rockets().strip() as *mut _) {
            unsafe { wants_to_go(rocket) };
        }
        loop {
            let rocket = self.rockets().next(&config, self.ammo()).map(CStr::to_owned);
            self.log_unknown();
            let Some(rocket) = rocket else { return };
            self.make_rocket(&rocket);
            self.rockets().is_coming(&rocket);
        }
    }

    /// What `Deed::RocketReady` is answered
    pub(super) fn next_rocket(self) -> u32 {
        let ready = self.rockets().next_ready(&self.config(), self.ammo());
        self.log_unknown();
        debug_assert!(ready >= NO_ROCKET);
        ready
    }

    pub(super) fn launch_next_rocket(self) {
        let (from, dir) = self.gun().aim;
        // The cartridges may be of different kinds, and the one that is fired says how fast.
        let ammo = if self.states().one_by_one {
            self.ammo().rounds.last().expect("a cartridge for the rocket").section
        } else {
            self.kind_name(false, self.ammo().head.kind)
        };
        self.launch(from, dir, Some(unsafe { CStr::from_ptr(ammo) }));
        self.tell_launched();
        self.rockets().drop_last();
    }

    /// The launcher under the barrel has fired.
    pub(super) fn launcher_flares(self) {
        self.hand().sound(c"sndShotG", At::Launcher);
        self.owner_shoots(true);
        self.flares(LAUNCHER);
    }

    pub(super) fn has_launcher(self) -> bool {
        self.has(LAUNCHER_ADDON)
    }

    /// The sound of the knife
    pub(super) fn sound_at_barrel(self, name: &CStr) {
        self.hand().sound(name, At::Barrel);
    }
}
