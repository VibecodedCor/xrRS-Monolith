//! What a mutant reads from the config: `CBaseMonster::Load`, `PostLoad` and `settings_overrides`

use super::super::controls::motions::Sources;
use super::super::settings::{Late, Parts, Settings};
use super::super::tables::Anim;
use super::*;
use crate::weather_config::Section;

/// `EVelocityParameters`
const STAND: u32 = 1 << 4;
const RUN: u32 = 1 << 2;

unsafe fn reads<R>(section: *const c_char, read: impl FnOnce(&Section) -> R) -> R {
    let config = crate::whole::config();
    read(&Section::new(&config, text(section)))
}

impl Beast {
    pub(super) unsafe fn loads(&self, section: *const c_char) {
        reads(section, |section| {
            self.nature.set(Nature::read(section));
            let parts = Parts::read(section);
            self.melee.reads(parts.reach);
            self.knows.learns_morale(&parts.morale);
            self.usual.set(Changeable::read(section));
            self.settings.set(self.usual.get());
            self.controls.read(section);
            self.way_learns();
            self.anomalies.set(parts.anomaly_radius, parts.anomaly_time);
            self.reads_harms(&parts.auras);
        });
    }

    /// The animations that its kind has, and how it speeds up
    pub(super) unsafe fn loads_motions(&self, section: *const c_char) {
        let Some(kind) = self.kind.get().as_ref() else { return };
        reads(section, |section| {
            let (has_no_fx, own) = kind.reads_speeds(section);
            let from = Sources { own, flags: self.common.motion_flags() };
            self.controls.load_motions(section, kind.animations(has_no_fx), &from);
            self.blows.set(section.ask_text(c"attack_params", true).map_or(null(), CStr::as_ptr));
        });
    }

    /// After its motions: strikes while it runs, and defence against being aimed at
    pub(super) unsafe fn loads_more(&self, section: *const c_char) {
        let Late { rush, defence } = reads(section, Late::read);
        self.on_move.set(rush);
        if rush.enabled {
            self.controls.learns_motion(Anim::AttackOnRunLeft as u32, text(rush.left), RUN);
            self.controls.learns_motion(Anim::AttackOnRunRight as u32, text(rush.right), RUN);
        }
        if defence.has {
            self.controls.learns_motion(Anim::AntiAimAbility as u32, text(defence.animation), STAND);
            self.learns_defence(&defence);
        }
    }

    /// It comes into the world: its spawn may change some settings.
    pub(super) unsafe fn has_come(&self) {
        const CHANGES: &CStr = c"settings_overrides";
        let mut settings = self.usual.get();
        let spawn = (*self.object.life()).ini;
        if !spawn.is_null() && has_section_in(spawn, CHANGES) {
            settings.change(&Section::new(&config_of(spawn), CHANGES), false);
        }
        self.settings.set(settings);
    }
}
