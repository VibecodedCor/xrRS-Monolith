//! What a mutant hears, sees and feels, how hits go through its skin, and how it strikes: `base_monster_feel.cpp` and `CBaseMonster::Hit`

use super::super::common::{feels_hit, hears, is_food, Ask as Feel, Hit, Noise, Strike};
use super::super::fight::xr_rs_mfight_hit_effect;
use super::super::kind::Event;
use super::super::knows::{known, Deed as Known};
use super::super::powers::bloodsucker::xr_rs_mutant_sucker_is_critical;
use super::super::states::kinds::Whole;
use super::person::*;
use super::*;
use crate::hit::{kind, Blow as Harmed, PackedPlace};
use crate::object::Kind as Sort;
use crate::rules::Game as Rules;
use crate::scripts::bind::offer::Pointer;
use crate::scripts::calls::Function;
use crate::scripts::records::Hit as Told;
use crate::whole::send_hit;
use std::ffi::CString;

/// `ALife::eRelationTypeNeutral`
const NEUTRAL: u32 = 1;
/// `SOUND_TYPE_WEAPON_SHOOTING`
const SHOOTING: u32 = super::super::memory::noise::SHOOTING;
/// `SOUND_TYPE_WEAPON_BULLET_HIT`
const BULLET_HIT: u32 = super::super::memory::noise::BULLET_HIT;
/// `eMonsterSoundTakeDamage`
const PAIN: u32 = 5;
/// `RAND_MAX`
const MOST: i32 = 0x7fff;

/// Calls a function of the scripts that may forbid something. If there is none, nobody does.
pub(super) unsafe fn may(name: &str, ask: impl FnOnce(Function) -> bool) -> bool {
    Function::find_for::<bool>(name.as_bytes()).is_none_or(ask)
}

impl Beast {
    /// Where it stands, whoever moves it meanwhile
    unsafe fn stands(&self) -> &Cell<Vec3> {
        &*(&raw const (*self.object.form()).place.c).cast()
    }

    /// `is_relation_enemy`
    unsafe fn dislikes(&self, who: Who) -> bool {
        self.is_foe_of(who)
    }

    pub(super) unsafe fn takes_for_enemy(&self, who: Who) -> bool {
        let Some(life) = game().life_of(who) else { return false };
        (*self.being.get()).team != (*life.being).team && self.dislikes(who) && life.is_alive()
    }

    /// `is_relation_enemy` of a controller: does it let somebody be?
    pub(crate) unsafe fn likes(&self, who: Who) -> bool {
        let Some(controller) = self.kind().and_then(Kind::controller) else { return false };
        if object(who).section().c_str().unwrap_or_default() == c"stalker_zombied" {
            return true;
        }
        let community = self.community_of(who);
        !community.is_null() && *community != 0 && super::super::powers::controller::xr_rs_mutant_controller_likes(controller, community)
    }

    /// `feel_sound_new`. `data`: what the sound knows of itself, or null
    pub(crate) unsafe fn hears(&self, who: Who, kind: u32, place: Vec3, power: f32) {
        let life = game().life_of(who);
        let most = self.common.hears_up_to.get();
        let noise = Noise {
            who,
            place,
            center: center(self.object),
            node: life.map_or(0, |_| cell_of(object(who))),
            now: game().now(),
            kind,
            power,
            range: if most >= 0.0 { most } else { self.settings().hears_until },
            is_alive: self.life().is_alive(),
            is_own: who == self.me(),
            is_of_somebody: life.is_some(),
        };
        let answer = |what, a: u32, _: u32| {
            match what {
                Feel::IsEnemy => return self.takes_for_enemy(who).into(),
                Feel::TellScript => {
                    self.tells_of_sound(who, kind, place, f32::from_bits(a));
                }
                _ => (),
            }
            0
        };
        hears(&noise, &self.knows, self.stands(), self.settings(), Rules(&answer));
    }

    /// `feel_vision_isRelevant`
    pub(super) unsafe fn minds(&self, who: Who, is_visible: bool) -> bool {
        let answer = |what, _: u32, _: u32| match what {
            Feel::IsSomebody => object(who).is(Sort::Entity).into(),
            Feel::IsSomebodyAlive => game().life_of(who).is_some_and(|life| life.is_alive()).into(),
            Feel::IsEnemy => self.takes_for_enemy(who).into(),
            Feel::IsMutant => (!game().beast(who).is_null()).into(),
            Feel::TellEnemy => {
                self.knows.learn_from(&(*game().beast(who)).knows);
                0
            }
            _ => 0,
        };
        self.common.sees(self.life().is_alive(), is_visible, Rules(&answer))
    }

    /// `useful`: may it eat that?
    pub(super) unsafe fn may_eat(&self, what: Object) -> bool {
        let is_corpse = game().life_of(what.address()).is_some_and(|life| !life.is_alive());
        let answer = |ask, _: u32, _: u32| match ask {
            Feel::IsAccessible => self.zones().allow_place(what.position()).into(),
            Feel::IsNodeValid => level(|graph| graph.valid(cell_of(what))).into(),
            // Its cell may not be that of where it lies.
            Feel::CorrectNode => {
                let cell = level(|graph| graph.vertex_id(what.position()));
                if !level(|graph| graph.valid(cell)) {
                    return 0;
                }
                *(*what.life()).ground.cast::<u32>() = cell;
                1
            }
            Feel::IsNodeAccessible => self.zones().allow_cell(cell_of(what)).into(),
            _ => 0,
        };
        is_food(is_corpse, Rules(&answer))
    }

    /// `HitSignal`
    pub(crate) unsafe fn feels(&self, amount: f32, dir: Vec3, who: Who, bone: i16) {
        let answer = |what, side: u32, _: u32| {
            match what {
                Feel::IsAlive => return self.life().is_alive().into(),
                Feel::HearHit => match Object::new(who.cast_mut()) {
                    Some(hitter) => self.hears_as_told(who, SHOOTING, hitter.position()),
                    // Whoever it was is gone: it hears the hit where it stands.
                    None => self.hears_as_told(who, BULLET_HIT, self.object.position()),
                },
                Feel::Pain => {
                    self.says(PAIN, 0);
                }
                Feel::Flinch => self.steers(|controls| controls.show_hit(side, 1.0, game().now())),
                Feel::TellOfHit => {
                    self.tells_of_hit(who, amount, dir, bone);
                }
                Feel::IsNeutral => return (game().life_of(who).is_some() && game().relation(self.object, who) == NEUTRAL).into(),
                Feel::AddEnemy => {
                    self.learns(Known::NoteEnemy, who);
                }
                _ => (),
            }
            0
        };
        feels_hit(dir, bone >= 0, &self.knows, who, game().now(), self.stands(), Rules(&answer));
    }

    /// Through `feel_sound_new`, as any other sound
    unsafe fn hears_as_told(&self, who: Who, kind: u32, place: Vec3) {
        self.hears(who, kind, place, 1.0);
    }

    /// `CBaseMonster::Hit`: does it reach the mutant? Its skin, wounds and scripts may change it.
    pub(super) unsafe fn takes_hit(&self, blow: *mut Harmed) -> bool {
        let nature = self.nature.get();
        let hit = Hit {
            power: (*blow).power,
            armor_piercing: (*blow).armor_piercing,
            skin: nature.armor[0],
            share: nature.armor[1],
            is_strike: (*blow).kind == kind::STRIKE,
            is_bullet: (*blow).kind == kind::FIRE_WOUND,
            is_invulnerable: self.is_invulnerable(),
            is_alive: self.life().is_alive(),
            is_wounded: self.is_wounded(),
        };
        let answer = |what, power: u32, is_held: u32| match what {
            Feel::Wound => {
                self.may_be_wounded((*blow).bone, (*blow).power);
                0
            }
            Feel::ScriptAllows => {
                (*blow).power = f32::from_bits(power);
                if is_held != 0 {
                    (*blow).add_wound = false;
                }
                let mut told = Told::of(&*blow, self.face_of((*blow).who));
                let allows = may("_G.CBaseMonster__BeforeHitCallback", |ask| {
                    ask.ask::<bool>((Pointer(self.face()), Pointer(&raw mut told), f64::from((*blow).bone)))
                });
                if allows {
                    self.applies(&told, blow);
                }
                allows.into()
            }
            _ => 0,
        };
        self.common.takes_hit(&hit, Rules(&answer))
    }

    /// `ApplyScriptHit`: what scripts made of a hit
    pub(super) unsafe fn applies(&self, told: &Told, blow: *mut Harmed) {
        told.apply(&mut *blow);
    }

    pub(super) unsafe fn face(&self) -> *mut crate::scripts::records::GameObject {
        game().face(self.me())
    }

    unsafe fn face_of(&self, who: Option<Object>) -> *mut crate::scripts::records::GameObject {
        who.map_or(null_mut(), |who| game().face(who.address()))
    }

    /// `HitEntity`. `dir` as the mutant sees it
    pub(super) unsafe fn strikes(&self, whom: Who, power: f32, impulse: f32, dir: Vec3, how: u32, shows_claws: bool) {
        let game = game();
        let mut impulse = impulse;
        let is_player = !whom.is_null() && whom == game.actor();
        if self.common.is_a(Whole::Controller) && is_player && person().is_some_and(|person| !person.is_god()) {
            self.happens(Event::Hits, 0, 0);
        }
        if self.kind().and_then(Kind::sucker).is_some_and(|sucker| xr_rs_mutant_sucker_is_critical(sucker, mind::rand(), MOST)) {
            impulse *= 10.0;
        }

        let hit_dir = Cell::new(Vec3::ZERO);
        let strike = Strike {
            power,
            stagger_factor: if is_player { person().map_or(0.0, |person| person.stagger()) } else { 0.0 },
            now: game.now(),
            is_alive: self.life().is_alive(),
            is_at_enemy: !whom.is_null() && !object(whom).goes() && self.knows.shown.enemy.get() == whom,
            is_at_actor: is_player,
            shows_claws,
        };
        let answer = |what, a: u32, _: u32| {
            match what {
                Feel::Hit => {
                    hit_dir.set(self.object.place().transform_dir(dir).normalize());
                    let whom = object(whom);
                    let blow = Harmed { bone: root_of(whom), impulse, kind: how, ..self.blow_of(hit_dir.get(), power) };
                    send_hit(whom.id(), &blow);
                }
                Feel::Claws => {
                    let looks = (*crate::engine_device::data()).numbers.direction;
                    if let Some(windows) = crate::interface::game_windows::now() {
                        windows.show_claws(crate::mutants::fight::claws(looks, hit_dir.get()));
                    }
                }
                Feel::Stagger => {
                    if let Some(person) = person() {
                        person.staggers(a);
                    }
                }
                Feel::HasHitEffect => return cameras().has_camera(effect_id::BIG_HIT as i32).into(),
                Feel::HitEffect => {
                    let section = self.thing.with_section(|section| section.ask_text(c"actor_hit_effect", true).map(CStr::to_owned));
                    if let (Some(section), Some(person)) = (section, person()) {
                        let [_, camera, _] = person.camera();
                        let id = xr_rs_mfight_hit_effect(&camera.normalize_safe(), &dir.normalize_safe());
                        let name = CString::new(format!("{}_{id}", section.to_string_lossy())).unwrap();
                        tints(effect_id::BIG_HIT, name.as_ptr(), Power::Fixed(power));
                    }
                }
                _ => (),
            }
            0
        };
        self.common.strikes(&strike, &self.knows, Rules(&answer));
    }

    /// Of itself, with nothing but a direction and its power
    pub(super) unsafe fn blow_of(&self, dir: Vec3, power: f32) -> Harmed {
        let id = self.object.id();
        Harmed { dir, power, who_id: id, weapon_id: id, place: PackedPlace(Vec3::ZERO), ..Harmed::NONE }
    }

    /// `Hit_Psy`
    pub(super) unsafe fn hurts_mind(&self, whom: Object, power: f32) {
        send_hit(whom.id(), &Harmed { kind: kind::TELEPATIC, ..self.blow_of(Vec3::new(0.0, 1.0, 0.0), power) });
    }

    /// `get_enemy_strength`: 1 weak to 4 very strong, 0 without one
    pub(crate) unsafe fn strength_of_enemy(&self) -> u32 {
        if self.knows.shown.enemy.get().is_null() { 0 } else { crate::rules::orders::enemy_strength(self.knows.shown.danger.get()) }
    }

    /// `script_combat_substate`: `EMonsterState` that a script proposes, or -1
    pub(super) unsafe fn asks_script_what_to_do(&self) -> u32 {
        let enemy = self.knows.shown.enemy.get();
        if enemy.is_null() {
            return u32::MAX;
        }
        let answer = |_, _: u32, _: u32| {
            let Some(ask) = Function::find_for::<i32>(b"_G.CMonsterCombatAction") else { return u32::MAX };
            let distance = object(enemy).position().distance_to(self.place());
            const MAY_JUMP: bool = false; // No mutant has said that it can.
            ask.ask::<i32>((Pointer(self.face()), Pointer(game().face(enemy)), distance, f64::from(self.strength_of_enemy() as i32), MAY_JUMP)) as u32
        };
        self.common.script_state(game().frame(), Rules(&answer))
    }

    /// `update_pos_by_grouping_behaviour`: the others push it, so that they do not stand in each other.
    pub(super) unsafe fn keeps_apart(&self) {
        let nature = self.nature.get();
        let (strength, range) = (nature.separate_factor, nature.separate_range);
        if !crate::leftovers::rules::keeps_apart(strength, range) {
            return;
        }
        let from = self.place();
        let force = self.pushed_by.get().as_ref().map_or(Vec3::ZERO, |squad| squad.push(self.me(), from, strength, range, &living::WORLD));
        let place = Cell::new(from);
        let cell = self.cell();
        let new_cell = Cell::new(cell);
        let answer = |what, _: u32, _: u32| {
            match what {
                Feel::FindNode => {
                    new_cell.set(straight(cell, from, place.get()));
                    return level(|graph| graph.valid(new_cell.get())).into();
                }
                Feel::Slide => {
                    place.set(self.would_get(place.get()));
                }
                Feel::IsPlaceValid => return level(|graph| graph.valid_position(place.get())).into(),
                Feel::MoveThere => {
                    self.puts_body(place.get());
                    self.object.set_position(place.get());
                    *(*self.object.life()).ground.cast::<u32>() = new_cell.get();
                }
                _ => (),
            }
            0
        };
        self.common.is_pushed(game().now(), force, &place, Rules(&answer));
    }

    /// `on_kill_enemy`
    pub(super) unsafe fn has_killed(&self, whom: Object) {
        let who = if game().life_of(whom.address()).is_some() { whom.address().cast_const() } else { null() };
        if !who.is_null() {
            self.learns(Known::NoteCorpse, who);
        }
        self.knows.forget(known::HITS, who);
        self.knows.forgets_noises();
    }
}

/// `LL_GetBoneRoot`
pub(super) unsafe fn root_of(whom: Object) -> u16 {
    models::root(bones(whom))
}
