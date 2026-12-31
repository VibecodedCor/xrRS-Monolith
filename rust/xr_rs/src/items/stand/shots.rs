//! What the machine gun on a stand does and in which order: the actions of whoever stands there, its shots, and loading. From
//! `CWeaponStatMgun`.

use super::turret::SAME;
use super::{motion, scripts, time, Gun, NO_BONE};
use crate::interface::hud_page::{words, Weapon};
use core::sync::atomic::Ordering::Relaxed;
use std::ffi::CString;
use crate::bullet::{random_dir, Force};
use crate::bullet_list::Shot;
use crate::camera_lists;
use crate::items::holder;
use crate::items::gun::doors::effect::SHOT;
use crate::view_effects::ffi::{CameraMotion, StrengthOf};
use crate::math::crt::rand;
use crate::engine_device::data;
use crate::game_sound::calls::Who;
use crate::game_sound::ffi::{xr_rs_hand_sounds_move, xr_rs_hand_sounds_play, xr_rs_hand_sounds_stop, Heard};
use crate::items::flash::{at, MUZZLE};
use crate::items::bag::BagKept;
use crate::items::boxes;
use crate::items::magazine::{AmmoBox, Cartridge, Loader, Supplies};
use crate::items::stand::list;
use crate::math::scalar::clamp;
use crate::math::Vec3;
use crate::object::Object;
use crate::player::Player;
use crate::shooting::shell_seen;
use crate::shots::shoot;
use crate::scripts::bind::offer::Pointer;
use crate::scripts::ask;
use crate::scripts::game_class::GameClass;
use crate::vehicles::mounts::{FIRE, HOLD, LET_GO, LOAD, RELOAD, STOP, TAKE, TRIGGER};
use crate::weapon::{all_ammo, gun_shot, Stock};
use crate::whole::everybody;
use core::ffi::{c_char, CStr};
use core::ptr::{null, null_mut};

/// `ALife::eHitTypeFireWound`
const FIRE_WOUND: u32 = 8;

impl Gun {
    // ---- its ammunition ----

    pub(super) fn kind_name(self, kind: u32) -> *const c_char {
        self.it().turret.text(list::AMMUNITION, kind as usize).map_or(null(), CStr::as_ptr)
    }

    /// What is in it, or would be
    fn loaded_kind(self) -> u32 {
        let ammo = &self.it().ammo;
        ammo.rounds.last().filter(|_| ammo.head.loaded != 0).map_or(ammo.head.kind, |round| round.kind).into()
    }

    pub(super) fn kinds(self) -> u32 {
        self.it().turret.count(list::AMMUNITION) as u32
    }

    pub(super) fn make_cartridge(self, kind: u8) -> Cartridge {
        unsafe { boxes::cartridge(self.kind_name(kind.into()), kind, 1.0) }
    }

    fn bag<'a>(self) -> Option<&'a BagKept> {
        self.it().owner.and_then(|owner| unsafe { boxes::bag_of(owner) })
    }

    /// `GetAmmoCount_forType`
    pub(super) fn count_of(self, kind: u32) -> u32 {
        self.bag().map_or(0, |bag| unsafe { boxes::count(bag.all.iter(), self.kind_name(kind)) })
    }

    /// `IsReloadConsume`: whether loading takes cartridges from the owner. A script may decide.
    fn takes(self) -> bool {
        let it = self.it();
        match it.names.takes_ammo.to_bytes() {
            b"" | b"false" => false,
            b"true" => true,
            _ => {
                let name = it.names.takes_ammo.clone();
                unsafe { scripts::takes_ammo(self.object(), name.to_bytes(), it.owner) }
            }
        }
    }

    fn takes_now(self) -> bool {
        !self.it().turret.head.unlimited && self.takes()
    }

    fn with_loader(self, takes: bool, work: impl FnOnce(&mut Loader<Pouch>)) {
        // SAFETY: the gun stays, and nobody else holds a reference to its ammunition.
        work(&mut unsafe { Loader::new(&mut self.it().ammo, &mut Pouch { gun: self, takes }) });
        self.show_bullets();
        self.share();
    }

    /// `SetAmmoElapsed`
    pub(super) fn set_count(self, count: i32) {
        let count = count.max(0).min(self.it().ammo.head.size);
        self.with_loader(false, |loader| loader.set_count(count as u32));
    }

    /// `SetAmmoType`
    pub(super) fn set_kind(self, kind: u8) {
        self.it().ammo.head.kind = kind;
        self.unload(self.takes_now());
        self.it().ammo.head.locked = 1;
        self.load();
        self.it().ammo.head.locked = 0;
        self.it().turret.head.next_kind = SAME;
    }

    /// `ReloadMagazine`
    fn load(self) {
        self.with_loader(self.takes_now(), |loader| {
            loader.reload_on_stand();
        });
    }

    /// `UnloadMagazine`
    pub(super) fn unload(self, keep: bool) {
        self.with_loader(false, |loader| loader.unload(keep, true));
    }

    /// `BarrelAmmoElapsedCorrecting`, after the number of cartridges in the magazine of all has changed
    pub(super) fn share(self) {
        let loaded = self.it().ammo.head.loaded;
        self.it().turret.share(loaded);
    }

    /// `UpdateBulletVisibility`. It counts them in 16 bits.
    fn show_bullets(self) {
        let it = self.it();
        let seen = usize::from(it.ammo.head.loaded as u16);
        for (i, &bone) in it.bones.bullets.iter().enumerate() {
            self.show_bone(bone, i < seen, false);
        }
    }

    // ---- what it does ----

    /// `FireStart` and `FireEnd`
    fn pull(self, on: bool) {
        let it = self.it();
        if on && it.turret.head.heat.stopped != 0 {
            return;
        }
        it.works = on;
        if !on {
            it.flame_goes();
            if let (Some(cameras), Some(_)) = (camera_lists::of_player(), self.player()) {
                cameras.remove_camera(SHOT);
            }
            self.it().turret.flames_go();
        }
    }

    /// `switch2_Idle`
    fn rests(self) {
        self.it().turret.rests();
        self.pull(false);
        self.is_quiet();
    }

    /// `switch2_Fire`
    fn fires(self) {
        if self.it().ammo.rounds.is_empty() {
            return self.sounds_at_joint(c"sndEmpty");
        }
        let already = self.it().works;
        if self.it().turret.fires(already) {
            self.pull(true);
            self.is_quiet();
        }
    }

    /// `switch2_Reload`
    fn reloads(self) {
        let (loaded, size) = (self.it().ammo.head.loaded, self.it().ammo.head.size);
        if !self.it().turret.needs_reload(loaded, size) {
            return;
        }
        let nothing = self.takes() && (self.bag().is_none() || all_ammo(&mut Pouch { gun: self, takes: true }, 0) == 0);
        let next = self.it().turret.head.next_kind; // the script may have changed it
        if nothing || next != SAME && self.count_of(next.into()) == 0 {
            self.it().turret.head.next_kind = SAME;
            return;
        }
        self.pull(false);
        self.it().turret.reloads();
        self.sounds_at_joint(c"sndReload");
        self.plays(if loaded == 0 { motion::LOADS_EMPTY } else { motion::LOADS });
    }

    /// `Action`: one of [`super::deed`]
    pub(super) fn act(self, what: u32, on: bool) {
        let what = match what {
            super::deed::FIRE => TRIGGER,
            super::deed::ACTIVATE => HOLD,
            super::deed::RELOAD => LOAD,
            _ => return,
        };
        match self.it().turret.action(what, on) {
            FIRE => self.fires(),
            STOP => self.rests(),
            RELOAD => self.reloads(),
            happens @ (TAKE | LET_GO) => {
                self.rests();
                unsafe { self.take(happens == TAKE) };
            }
            _ => {}
        }
    }

    // ---- a frame ----

    /// `UpdateReload`
    pub(super) fn loads_on(self, passed: f32) {
        let place = self.bone_place(self.it().bones.joints[0]);
        unsafe { xr_rs_hand_sounds_move(&mut self.it().sounds, c"sndReload".as_ptr(), &place) };
        if !self.it().turret.waits(passed) {
            return;
        }
        let next = core::mem::replace(&mut self.it().turret.head.next_kind, SAME);
        if next != SAME {
            self.it().ammo.head.kind = next;
        }
        self.load();
        self.rests();
    }

    /// `UpdateFire`
    pub(super) fn shoots_on(self, passed: f32) {
        let it = self.it();
        it.waits -= passed;
        if !it.names.shots.flame.is_empty() && it.flash.burns(MUZZLE) {
            it.flash.move_flame(MUZZLE, &at(&it.turret.head.fire_bone, it.turret.head.fire_at));
        }
        it.flash.fades(&mut it.numbers.light, passed);
        let works = it.works;
        let too_hot = it.turret.frame(passed, works);
        if !works {
            it.waits = clamp(it.waits, 0.0, f32::MAX);
            return;
        }
        if too_hot {
            return self.pull(false);
        }
        if self.is_out() {
            return self.rests();
        }
        let count = self.it().turret.barrels.len();
        for i in 0..count {
            if self.is_out() {
                return self.rests();
            }
            let loaded = self.it().ammo.head.loaded;
            if self.it().turret.barrel_fires(i, loaded) {
                self.shot(Some(i));
            }
        }
        let it = self.it();
        if count == 0 && gun_shot(&mut it.waits, it.numbers.shot_time) {
            self.shot(None);
        }
    }

    fn is_out(self) -> bool {
        !self.it().turret.head.unlimited && self.it().ammo.rounds.is_empty()
    }

    /// `OnShot`, of the gun or of one of its barrels
    fn shot(self, barrel: Option<usize>) {
        let it = self.it();
        let (from, dir, loaded) = match barrel {
            Some(i) => {
                let barrel = &it.turret.barrels[i];
                (barrel.at, barrel.dir, barrel.loaded)
            }
            None => (it.turret.head.fire_at, it.turret.head.fire_dir, it.ammo.head.loaded),
        };
        self.fire_bullet(from, dir, it.ammo.head.size.wrapping_sub(loaded));
        let it = self.it();
        if !it.turret.head.unlimited {
            it.ammo.fired();
            self.show_bullets();
            if let Some(i) = barrel {
                it.turret.barrels[i].fired();
                self.share();
            }
        }
        if barrel.is_none() {
            self.plays(motion::SHOT);
        }
        self.flares(barrel);
        self.sounds(c"sndShoot", from, Some(self.shooter()));
        if barrel.is_none() {
            self.shakes();
        }
        // Once it was turned away by this. Nothing asks for that angle, but other things draw the numbers that follow.
        let spread = self.it().numbers.spread;
        everybody().random().rand_f_range(-spread, spread);
        everybody().random().rand_f_range(-spread, spread);
    }

    /// `FireBullet`
    fn fire_bullet(self, from: Vec3, dir: Vec3, number: i32) {
        let round = self.it().ammo.rounds.last().copied().unwrap_or(self.it().ammo.usual);
        let spread = self.spread(true);
        let dice = if spread / 3.0 == 0.0 { 0 } else { rand() };
        let dir = random_dir(dir, spread, unsafe { &mut *everybody().random_unlocked() }, dice);
        let n = &self.it().numbers;
        let by = &n.silencer_now;
        let mut shot = Shot {
            pos: from,
            dir,
            speed: n.bullet_speed * by.bullet_speed,
            force: Force { power: n.power[3] * by.power, impulse: n.impulse * by.impulse },
            distance: n.distance,
            air_resistance: n.air_resistance,
            hit_type: FIRE_WOUND,
            number,
            id: 0,
            frame: 0,
            time: 0,
            parent: self.shooter().id(),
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

    fn shooter(self) -> Object {
        self.it().owner.unwrap_or(self.object())
    }

    /// `GetFireDispersion`
    pub(super) fn spread(self, with_cartridge: bool) -> f32 {
        let it = self.it();
        if let Some(round) = it.ammo.rounds.last().filter(|_| with_cartridge) {
            it.cartridge_spread = round.numbers.spread;
        }
        let cartridge = if with_cartridge { it.cartridge_spread } else { 1.0 };
        let Some(owner) = it.owner else { return self.own_spread(cartridge) };
        let owner = Player::of(owner).map_or_else(|| unsafe { holder::spread(owner) }, Player::spread_at_stand);
        let it = self.it();
        it.turret.spread(it.numbers.spread, it.numbers.silencer_now.spread, cartridge, owner)
    }

    /// `GetBaseDispersion`
    pub(super) fn own_spread(self, cartridge: f32) -> f32 {
        let n = &self.it().numbers;
        n.spread * n.silencer_now.spread * cartridge
    }

    // ---- what is seen and heard of it ----

    fn flares(self, barrel: Option<usize>) {
        let it = self.it();
        let drops = barrel.map_or(it.bones.drop, |i| it.bones.barrels[i][1]);
        let shell = (drops != NO_BONE).then(|| self.bone_place(drops));
        let (frame, _) = time();
        let random = everybody().random();
        if let Some(i) = barrel {
            return it.turret.barrels[i].flares(frame, random, shell.as_ref());
        }
        let muzzle = at(&it.turret.head.fire_bone, it.turret.head.fire_at);
        let puff = |name: &CStr| {
            if !name.is_empty() {
                it.flash.puff(name, &muzzle, None, false, true);
            }
        };
        puff(&it.names.shots.shot);
        if it.numbers.has_light {
            it.flash.lights_up(&mut it.numbers.light, frame, random);
        }
        if !it.names.shots.flame.is_empty() {
            it.flash.flares(MUZZLE, &it.names.shots.flame, &muzzle, false, true);
        }
        if !it.names.shots.smoke.is_empty() {
            it.flash.puff(&it.names.shots.smoke, &muzzle, None, false, true);
        }
        let camera = unsafe { (*data()).numbers.position };
        if let Some(shell) = shell.filter(|shell| !it.names.shots.shells.is_empty() && shell_seen(&camera, shell)) {
            it.flash.puff(&it.names.shots.shells, &at(&muzzle, shell), Some(&Vec3::ZERO), false, true);
        }
    }

    /// The view of the player shakes.
    fn shakes(self) {
        /// `STM`
        const KIND: i32 = 0x53564D;
        let Some(cameras) = camera_lists::of_player().filter(|_| self.player().is_some() && self.it().camera == super::AT_GUN) else { return };
        let how = self.it().names.shakes.clone();
        if !how.is_empty() && how.as_c_str() != c"nil" {
            unsafe { cameras.go_along(KIND, &CameraMotion::named(how.as_ptr(), false, &StrengthOf::WHOLE), false) };
        }
    }

    fn sounds(self, name: &CStr, place: Vec3, who: Option<Object>) {
        let who = Who(who.map_or(null(), |who| who.address().cast_const()));
        let heard = Heard { place, who, in_hand: false, looped: false, index: u8::MAX, volume: 1.0, pitch: 1.0, delay: 1.0 };
        unsafe { xr_rs_hand_sounds_play(&mut self.it().sounds, name.as_ptr(), &heard) };
    }

    fn sounds_at_joint(self, name: &CStr) {
        self.sounds(name, self.bone_place(self.it().bones.joints[0]), self.it().owner);
    }

    /// Loading is not heard any more.
    fn is_quiet(self) {
        unsafe { xr_rs_hand_sounds_stop(&mut self.it().sounds, c"sndReload".as_ptr()) };
    }
}

/// What the owner of the gun has for it
struct Pouch {
    gun: Gun,
    /// Loading takes it from the owner.
    takes: bool,
}

impl Stock for Pouch {
    fn types(&self) -> u32 {
        u32::from(self.gun.kinds() as u8)
    }
    fn count(&mut self, kind: u32) -> u32 {
        self.gun.count_of(kind)
    }
}

// SAFETY of all of these: boxes are there, and names are those of sections.
impl Supplies for Pouch {
    fn find_box(&mut self, kind: u32) -> AmmoBox {
        self.box_named(self.gun.kind_name(kind)).map_or(null_mut(), |found| found.0)
    }
    fn has_kind(&mut self, kind: u8) -> bool {
        u32::from(kind) < self.gun.kinds()
    }
    fn load(&mut self, kind: u8) -> Cartridge {
        self.gun.make_cartridge(kind)
    }
    fn load_other(&mut self, kind: u8, _: bool) -> Cartridge {
        self.gun.make_cartridge(kind)
    }
    /// Nobody carries it.
    fn weight(&mut self, _: *const c_char) -> f32 {
        0.0
    }
    fn unlimited(&mut self) -> bool {
        !self.takes
    }
    fn has_inventory(&mut self) -> bool {
        self.gun.bag().is_some()
    }
    fn in_box(&mut self, b: AmmoBox) -> u16 {
        boxes::left(b)
    }
    fn section(&mut self, b: AmmoBox) -> *const c_char {
        boxes::section(b)
    }
    fn take(&mut self, b: AmmoBox, one: &mut Cartridge) -> bool {
        unsafe { boxes::take(b, one) }
    }
    fn throw_away(&mut self, b: AmmoBox) {
        unsafe { boxes::throw_away(b) }
    }
    fn box_named(&mut self, section: *const c_char) -> Option<(AmmoBox, u16, u16)> {
        unsafe { boxes::find_with_size(self.gun.bag(), section) }
    }
    fn put_back(&mut self, b: AmmoBox, count: u16) {
        boxes::put_back(b, count);
    }
    fn new_box(&mut self, count: u32, section: *const c_char) {
        if let Some(owner) = self.gun.it().owner {
            unsafe { boxes::give(owner, section, count) };
        }
    }
    fn take_out_rockets(&mut self) {}
    fn emptied(&mut self) {}
    fn unload(&mut self, keep: bool) {
        self.gun.unload(keep);
    }
    fn reload(&mut self) {
        self.gun.load();
    }
}

/// Tells about the gun at which the player stands, if that is so.
pub(crate) unsafe fn tell(player: Object, to: &mut Weapon) -> bool {
    let gun = Gun(super::OF_PLAYER.load(Relaxed));
    if gun.0.is_null() || gun.it().owner != Some(player) {
        return false;
    }
    to.kind = gun.it().ammo.head.kind.into();
    to.throws_grenades = false;
    to.ammo = words(gun.it().ammo.head.loaded);
    to.fire_mode = c"A".into();
    to.grenades = CString::default();
    to.tell_kinds(if gun.it().turret.head.unlimited { 0 } else { gun.kinds() as usize }, gun.kind_name(gun.loaded_kind()), |kind| gun.count_of(kind as u32));
    true
}
