//! What a knife does in the hands: it cuts instead of shooting. Its attacks are in [`crate::items::knife`]. From `WeaponKnife.cpp`.

use super::acts::sound;
use super::Arm;
use crate::area::{self, target};
use crate::bullet::Force;
use crate::items::carried::hit_kind;
use crate::items::knife::Knife;
use crate::items::magazine::Cartridge;
use crate::items::states::state::{FIRE, HIDDEN, HIDING, IDLE, SHOWING};
use crate::materials::xr_rs_materials_index_of;
use crate::math::{Matrix, Vec3, EPS_L};
use crate::object::{Kind as Part, Object};
use crate::weather_config::Section;
use crate::collide_form::Form;

/// `eFire2`
pub const FIRE2: u32 = 6;

impl Arm {
    pub(super) fn knife<'a>(self) -> &'a mut Knife {
        self.gun().knife.as_mut().expect("this is a knife")
    }

    /// `LoadFireParams`
    pub(super) fn read_knife_shots(self, from: &Section) {
        let difficulty = crate::game_settings::g_SingleGameDifficulty.get() as usize;
        let n = self.numbers();
        self.knife().read_shots(from, n.power[difficulty], n.critical_power[difficulty], n.impulse);
        for (attack, key) in self.knife().head.attacks.iter_mut().zip([c"hit_type", c"hit_type_2"]) {
            let name = from.ask_text(key, true).unwrap_or_default();
            attack.hit_type = hit_kind(&name);
        }
    }

    /// `Load`
    pub(super) fn read_knife(self, from: &Section) {
        self.knife().read(from);
        let mut to = super::acts::Reads(self);
        to.sound(from.name(), c"snd_shoot", c"sndShot", false, sound::SHOOTING);
        to.sound(from.name(), c"snd_draw", c"sndShow", false, sound::TAKING);
        to.sound(from.name(), c"snd_holster", c"sndHide", false, sound::HIDING);
        self.knife().material = unsafe { xr_rs_materials_index_of(c"objects\\knife".as_ptr()) };
    }

    /// `OnStateSwitch`
    pub(super) fn knife_enters(self, to: u32, from: u32) {
        let hand = self.hand();
        match to {
            IDLE => {
                hand.play_idle();
                hand.pending(false);
            }
            SHOWING => {
                hand.take();
                hand.play_first(c"anm_show");
                self.sound_at_barrel(c"sndShow");
            }
            HIDING if from != HIDING => {
                self.does().release();
                hand.play(c"anm_hide");
                self.sound_at_barrel(c"sndHide");
            }
            HIDDEN => {
                self.is_hidden();
                hand.pending(false);
            }
            FIRE | FIRE2 => {
                let second = to == FIRE2;
                self.knife().swings(second);
                if !hand.is_pending() {
                    hand.play(if second { c"anm_attack2" } else { c"anm_attack" });
                    hand.pending(true);
                }
            }
            _ => {}
        }
    }

    /// `OnAnimationEnd`: false if it is not for a knife to say what comes next
    pub(super) fn knife_motion_ended(self, state: u32) -> bool {
        let next = match state {
            HIDING => HIDDEN,
            FIRE | FIRE2 | SHOWING | IDLE => IDLE,
            _ => return false,
        };
        self.hand().switch_to(next);
        true
    }

    /// `OnMotionMark`: it cuts.
    pub(super) fn knife_marked(self, state: u32) {
        if state != FIRE && state != FIRE2 {
            return;
        }
        self.points();
        self.numbers().distance = self.knife().cuts(state == FIRE2);
        if let Some(owner) = self.owner() {
            let (from, dir) = self.aim_of(owner);
            self.strikes(owner, from, dir);
        }
    }

    /// `KnifeStrike`
    fn strikes(self, owner: Object, from: Vec3, dir: Vec3) {
        if self.is_ahead(owner, from, dir) {
            return self.cuts(from, dir, self.knife().straight());
        }
        if self.swings_at(from) == 0 {
            return self.cuts(from, dir, 1.0);
        }
        let mut i = 0;
        while let Some(shot) = self.knife().shot(i) {
            self.cuts(from, shot.dir, shot.strength);
            i += 1;
        }
    }

    /// `TryPick`: whether anything that is alive or moves is right ahead
    fn is_ahead(self, owner: Object, from: Vec3, dir: Vec3) -> bool {
        // `OPT_FULL_TEST`
        const EVERY: u32 = 0;
        let ray = area::RayDefs { start: from, dir, range: self.knife().head.cut.reach, flags: EVERY, target: target::OBJECT };
        let mut found = false;
        area::each_hit(&ray, core::ptr::null_mut(), |hit| {
            found = Object::new(hit.object).is_some_and(|object| object != owner);
            !found
        });
        found
    }

    /// `SelectHitsToShot`: how many bones around the end of the swing are hit
    fn swings_at(self, from: Vec3) -> usize {
        let Some(player) = self.player().filter(|_| self.is_in_view()) else { return 0 };
        let view = self.holder().map_or(Matrix::IDENTITY, |player| player.effects().seen_by_hands());
        let ball = self.knife().aims(&view, from);
        let (mut around, mut centers) = (Vec::new(), Vec::new());
        area::each_near(ball.p, ball.r, |object| {
            if object != player && object.is(Part::EntityAlive) {
                around.push(object);
                centers.push(object.center().unwrap_or(Vec3::ZERO));
            }
        });
        let mut is_hit = vec![false; around.len()];
        self.knife().choose(&centers, &mut is_hit);
        for (victim, _) in around.iter().zip(is_hit).filter(|(_, is_hit)| *is_hit) {
            let form = unsafe { Form::of(victim.shape()) };
            let bones = form.map_or(&[][..], |form| unsafe { form.elements() });
            if !bones.is_empty() {
                self.knife().sees(victim.id(), bones);
            }
        }
        self.knife().strikes(from)
    }

    /// `MakeShot`: the game counts a cut as a bullet that flies only as far as the knife reaches.
    fn cuts(self, from: Vec3, dir: Vec3, strength: f32) {
        let head = &self.knife().head;
        let mut round = Cartridge { material: self.knife().material, ..Cartridge::NONE };
        (round.numbers.hit, round.numbers.armor_piercing, round.numbers.mark_size) = (strength, EPS_L, head.mark_size);
        let force = Force { power: head.power, impulse: head.impulse };
        let hit_type = head.hit_type as u32;
        let ammo = self.ammo();
        if ammo.rounds.len() < 2 {
            ammo.rounds.resize(2, round);
        }
        ammo.head.loaded = ammo.rounds.len() as i32;
        let owner = self.owner().expect("somebody cuts");
        self.play_at(c"sndShot", from, owner.root(), self.is_in_view());
        self.send_shot(from, dir, self.numbers().bullet_speed, force, hit_type, 1.0, 0, &round);
    }
}
