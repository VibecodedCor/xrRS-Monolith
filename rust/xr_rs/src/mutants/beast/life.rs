//! What a mutant does again and again: `CBaseMonster::Think` and the like

use super::super::common::{Ask as Look, Reach, Run};
use super::super::fight;
use super::super::knows::known;
use super::super::states::tree::Deed as Thought;
use super::*;
use crate::npc_order::Ask as Step;
use crate::rules::Game as Rules;

impl Beast {
    /// `update_fsm`
    unsafe fn decides(&self) {
        self.goes_on();
        let state = self.state();
        let enemy = self.knows.shown.enemy.get();
        if !enemy.is_null() {
            let way = self.controls.way_ahead();
            let to_enemy = object(enemy).position().sub(self.place());
            self.common.looks_aside(&Run { way: way.unwrap_or(Vec3::ZERO), to_enemy, state, has_way: way.is_some() });
        }
        self.takes_pace();
        self.tells_squad(state);
    }

    /// `TranslateActionToPathParams`
    pub(super) unsafe fn takes_pace(&self) {
        self.controls.takes_pace(&self.common, self.on_move.get().enabled);
    }

    /// `update_enemy_accessible_and_at_home_info`
    unsafe fn watches(&self) {
        let enemy = Object::new(self.knows.shown.enemy.get().cast_mut());
        let place = enemy.map_or(Vec3::ZERO, Object::position);
        let cell = enemy.map_or(NONE, cell_of);
        let at = Reach {
            enemy: place,
            node: level(|graph| if graph.valid(cell) { graph.position(cell) } else { Vec3::ZERO }),
            now: game().now(),
            is_at_home: self.home.is_home(self.place(), self.home.most()),
            has_enemy: enemy.is_some(),
        };
        let answer = |what, x: u32, z: u32| match what {
            Look::IsEnemyAtHome => self.home.is_home(place, self.home.most()).into(),
            Look::IsAccessible => self.zones().allow_place(place.add(Vec3::new(f32::from_bits(x), 0.0, f32::from_bits(z)))).into(),
            Look::IsPlaceValid => level(|graph| graph.valid_position(place)).into(),
            Look::IsNodeValid => level(|graph| graph.valid(cell)).into(),
            _ => 0,
        };
        self.common.watches(&at, Rules(&answer));
    }

    /// `update_eyes_visibility`: the eyes of the dead, and of those near by
    unsafe fn shows_eyes(&self) {
        let nature = self.nature.get();
        let model = bones(self.object);
        if nature.left_eye_bone.is_null() || model.is_null() {
            return;
        }
        let eyes = [nature.left_eye_bone, nature.right_eye_bone].map(|name| models::find(model, name));
        if eyes.contains(&u16::MAX) {
            let (name, section) = (self.object.name(), self.object.section());
            let [name, section] = [&name, &section].map(|name| name.c_str().unwrap_or_default().to_string_lossy());
            panic!("{name}, section {section}, id {}: it has no such bones for its eyes", self.object.id());
        }
        let size = || fight::size_on_screen(&*models::range(models::look(model)), game().view(), &self.object.place());
        let shown = !self.life().is_alive() || size() > 0.05;
        let were_shown = models::seen(model) >> eyes[0] & 1 != 0;
        eyes.into_iter().for_each(|eye| models::show(model, eye, shown, true));
        if shown && !were_shown {
            models::forget(model);
            models::calculate(model, false);
        }
    }

    /// `CAnomalyDetector::update_schedule`
    unsafe fn feels_anomalies(&self) {
        if self.anomalies.is_active() {
            self.feels_near(self.anomalies.radius());
        }
        if let Some([new, old]) = self.anomalies.update(game().now()) {
            self.avoids(&new, &old);
        }
    }
}

impl Beast {
    /// It lives, and its turn has come.
    pub(super) unsafe fn thinks_on(&self) {
        self.controls.begins_to_act();
        self.remembers();
        if let Some(squad) = self.squad() {
            squad.think(self.me(), &living::WORLD);
        }
        self.decides();
    }

    /// `XrRsNpcStep`. False if that is not for Rust.
    pub(super) unsafe fn takes_own_step(&self, what: Step, a: u32) -> bool {
        match what {
            Step::CheckCorpse => self.knows.checks_eaten(),
            Step::WatchEnemy => self.watches(),
            Step::UpdateControls => self.steers(|controls| controls.update(true)),
            Step::PlanControls => self.steers(|controls| controls.update(false)),
            Step::ShowEyes => self.shows_eyes(),
            Step::UpdatePowers => {
                self.defends(Order::Defend);
                self.harms();
            }
            Step::ChangeMorale => self.knows.time_passes(a),
            Step::FeelAnomalies => self.feels_anomalies(),
            Step::EndState => {
                self.thinks(Thought::Stop, 0);
            }
            Step::EndPowers => {
                self.falls_silent();
                self.defends(Order::EndDefence);
            }
            _ => return false,
        }
        true
    }

    /// `reinit`
    pub(super) unsafe fn is_new(&self) {
        self.knows.reinit(self.cell());
        self.thinks(Thought::Reinit, 0);
        self.common.begins_again();
        self.steers(|controls| controls.begin_again());
        self.melee.begins();
        self.controls.play_what_it_wants();
        self.anomalies.begins_again();
    }

    /// Somebody or something is gone.
    pub(super) unsafe fn loses(&self, who: Who) {
        (*self.mind.get()).loses(who);
        self.controls.loses(who);
        if self.life().is_alive() {
            self.knows.forget(known::ENEMIES | known::NOISES | known::HITS | known::ENEMY | known::CORPSE, who);
            self.remembers();
            living::forget(who);
        }
        self.knows.forget(known::CORPSES, who);
        self.drops(who);
    }
}

impl Beast {
    /// `feel_touch_contact`
    pub(super) unsafe fn touches_one(&self, who: Who) {
        if self.anomalies.is_active() && self.is_new_anomaly(object(who)) {
            self.anomalies.touch(who, object(who).id());
        }
    }
}
