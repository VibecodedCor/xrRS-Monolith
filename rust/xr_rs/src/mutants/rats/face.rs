//! What happens to a rat as a whole, from its birth to its end: `ai_rat.cpp`, as the game knows it by `CAI_Rat` in
//! `src/xrGame/ai/monsters/rat.h`

use super::super::beast::living::{joins, leaves, squad_of};
use super::mind::lead;
use super::world::in_a_while;
use super::*;
use crate::entities::fields::{ALifeCreatureAbstractFields, ALifeMonsterRatFields};
use crate::graphics::hands::{self as models, Moves};
use crate::ground::point_of;
use crate::hit::{kind, Blow};
use crate::math::{Matrix, PI, PI_MUL_2};
use crate::mutants::settings::Settings;
use crate::navigation::here;
use crate::navigation::paths_ffi::find;
use crate::npc_order::Ask as Step;
use crate::common_npc::{Nature, Npc};
use crate::rules::living::Sort;
use crate::whole::{is, send_hit, Deed, What, Whole};
use core::ffi::CStr;
use core::ptr::null_mut;

/// `RatSpace::ERatSounds`. It never eats, so it has no sound for that.
mod sound {
    pub const DIES: u32 = 0;
    pub const IS_HIT: u32 = 1;
    pub const ATTACKS: u32 = 2;
    pub const VOICE: u32 = 3;
}

/// So many sounds a line of the config names at most
pub(super) const MOST: u32 = 100;

/// The line of the config, `ESoundTypes`, priority, channels
const SOUNDS: [(&CStr, u32, u32, u32); 4] = [
    (c"sound_death", 0x2002_0000, 0, u32::MAX),
    (c"sound_hit", 0x2001_0000, 1, u32::MAX),
    (c"sound_attack", 0x2000_2000, 2, 1 << 30 | 2),
    (c"sound_voice", 0x2000_4000, 4, 1 << 31 | 1),
];

/// In the order of `pose` in `small.rs`
const POSES: [&CStr; super::small::POSES] =
    [c"norm_death", c"norm_death_2", c"attack_3", c"norm_idle_1", c"norm_run_fwd_1", c"norm_run_fwd", c"norm_walk_fwd", c"norm_turn_ls", c"norm_turn_rs"];
const IDLE: usize = 3;
/// A model may be without these: running and walking.
const MAY_BE_MISSING: core::ops::RangeInclusive<usize> = 5..=6;

impl Rat {
    unsafe fn begins(&self) {
        let random = game().random();
        let around = || 10.0 * (random.rand_f() - random.rand_f());
        self.starts(Vec3::new(around(), around(), around()));
        self.fall.set(Fall { impulse: 0.0, ..self.fall.get() });
    }

    unsafe fn moves(&self) -> Moves {
        let look = self.object.visual();
        let bones = if look.is_null() { null_mut() } else { models::bones(look.cast()) };
        if bones.is_null() { null_mut() } else { models::moves(bones) }
    }

    unsafe fn plays(&self, motion: u32) {
        models::play_known(self.moves(), motion);
    }

    unsafe fn says(&self, sound: u32) {
        self.cries(sound, 0, 0);
    }

    pub(super) unsafe fn says_something(&self) {
        self.cries(sound::VOICE, 45_000, 15_000);
    }

    // ---- it comes and goes

    /// `Load`
    unsafe fn reads(&self, deed: Deed) {
        self.begins();
        self.thing.usual(deed);
        let random = game().random();
        // Nobody wants these two any more, but the random numbers go on as they always did.
        random.rand_f();
        random.rand_f();
        let links = self.links();
        self.thing.with_section_of_game(deed.text(), |section| {
            let settings = settings::Rat::read(section);
            self.settings.set(settings);
            self.own.set(Own { recoiled: settings.recoiled, ..self.own.get() });
            let eyes = &(*links.present).eye_shift;
            eyes.set(Vec3 { y: section.float(c"EyeYShift"), ..eyes.get() });
            (*links.condition).max_health = section.float(c"MaxHealthValue");
            self.fall.set(Fall { mass: section.float(c"corp_mass"), ..self.fall.get() });
        });
        let [active_min, active_max] = self.usual_pace();
        self.spawn.set(Spawn { active_min, active_max, ..self.spawn.get() });
    }

    /// `reload`
    unsafe fn reads_again(&self, deed: Deed) {
        self.thing.usual(deed);
        self.thing.with_section_of_game(deed.text(), |section| {
            let name = |line| section.ask_text(line, true).unwrap_or_default();
            let bone = name(c"bone_head");
            for (id, (line, noise, priority, channels)) in SOUNDS.into_iter().enumerate() {
                self.learns_sound(id, name(line), bone, [noise, priority, channels]);
            }
        });
    }

    /// `net_Spawn`
    unsafe fn comes(&self, deed: Deed) -> bool {
        if !self.thing.usual(deed) {
            return false;
        }
        joins(self.me());
        let links = self.links();
        let record = self.thing.record(deed);
        let (creature, rat) = (record.of::<ALifeCreatureAbstractFields>(), record.of::<ALifeMonsterRatFields>());

        let turned = &*links.turned;
        for (i, to) in [-creature.torso[0], 0.0].into_iter().enumerate() {
            turned.now[i].set(to);
            turned.wanted[i].set(to);
        }
        turned.speed.set(PI_MUL_2);
        let present = &*links.present;
        present.eye_fov.set(rat.eye_fov);
        present.eye_range.set(rat.eye_range);
        (*links.condition).health = creature.health;
        self.spawn.set(Spawn {
            slow: rat.min_speed,
            fast: rat.max_speed,
            attack: rat.attack_speed,
            pursuit: rat.max_pursuit_radius,
            home_radius: rat.max_home_radius,
            bite: rat.hit_power,
            bite_interval: rat.hit_interval.into(),
            attack_distance: rat.attack_distance,
            attack_angle: rat.attack_angle / 180.0 * PI,
            luck: rat.attack_success_probability,
            morale_success: rat.morale_success_attack_quant,
            morale_death: rat.morale_death_quant,
            morale_fear: rat.morale_fear_quant,
            morale_restore: rat.morale_restore_quant,
            morale_interval: rat.morale_restore_time_interval.into(),
            morale_least: rat.morale_min_value,
            morale_most: rat.morale_max_value,
            morale_normal: rat.morale_normal_value,
            ..self.spawn.get()
        });

        let vertex = u32::from((*self.object.stands_on()).point);
        let terrain = here::map().expect("rats need a map").graph().vertex(vertex).terrain;
        let is_liked = self.likes(terrain) != 0;
        let moves_home_at = is_liked.then(in_a_while);
        present.speed.set(rat.max_speed);

        let start = if self.is_alive() { self.leader().position() } else { self.object.position() };
        let path = self.thing.with_own_section(c"patrol", |section| section.ask_text(c"way", false).map(|way| find(way.to_bytes()))).flatten();
        self.spawns(start, vertex, moves_home_at, path.is_some());
        if self.is_alive() {
            self.decides(|mind| mind.join());
        }
        if let Some(point) = point_of(self.cell()) {
            (*self.object.stands_on()).point = point;
        }
        self.stops_ways();

        let moves = self.moves();
        let find_pose = |i: usize| if MAY_BE_MISSING.contains(&i) { models::motion(moves, POSES[i].as_ptr()) } else { models::needed_motion(moves, POSES[i].as_ptr()) };
        self.poses.set(core::array::from_fn(find_pose));
        self.plays(self.poses.get()[IDLE]);
        if self.is_alive() {
            self.group().acted_at.set(0);
        }
        self.may_be_taken(false);
        if let Some(path) = path {
            self.path.set(path);
        }
        true
    }

    fn spawns(&self, start: Vec3, vertex: u32, moves_home_at: Option<u32>, on_path: bool) {
        let own = self.own.get();
        // SAFETY: it is its own body.
        let body = unsafe { self.body() };
        self.own.set(Own {
            start,
            home: start,
            hpb: Vec3::new(-body.yaw, -body.pitch, 0.0),
            speed: self.spawn.get().fast,
            is_dead: false,
            here: vertex,
            there: vertex,
            moves_home_at: moves_home_at.unwrap_or(own.moves_home_at),
            on_path,
            path_at: if on_path { 0 } else { own.path_at },
            ..own
        });
    }

    /// `Hit`
    unsafe fn is_hit(&self, deed: Deed) {
        self.thing.usual(deed);
        if self.object.body().is_some() {
            self.is_hit_as_thing(deed);
        } else {
            let blow = deed.blow();
            self.fall.set(Fall { impulse: blow.impulse, place: blow.place.0, dir: blow.dir, kind: blow.kind, ..self.fall.get() });
        }
    }

    // ---- its steps

    /// `take_step`. None if that is not for it
    unsafe fn takes_step(&self, what: Step) -> Option<u32> {
        match what {
            Step::IsBody => return Some(self.object.body().is_some().into()),
            Step::MakeBody => self.gets_body(),
            Step::IsThing => return Some(self.is_useful().into()),
            Step::LieAbout => self.lies_about(),
            Step::FrameSeconds => return Some(self.thing.now().1.to_bits()),
            Step::MoveRat => self.goes_on(),
            Step::LeadSquad => {
                let mut squad_count = self.own.get().squad_count;
                lead(self, &mut squad_count, self.me());
                self.own.set(Own { squad_count, ..self.own.get() });
            }
            Step::FindLeader => {
                let squad = squad_of(self.me()).expect("a rat is in a squad");
                if !game().life_of(squad.leader()).is_some_and(|life| life.is_alive()) {
                    squad.set_leader(self.me());
                }
            }
            Step::Bite => self.fights(),

            Step::BecomeThing => self.may_be_taken(true),
            Step::Scream => self.says(sound::DIES),
            Step::LeaveGroup => {
                self.encourages(self.spawn.get().morale_death);
                self.decides(|mind| {
                    mind.leave();
                    mind.o.is_dead = true;
                });
                let alive = &self.group().alive;
                alive.set(alive.get().wrapping_sub(1));
            }
            _ => return None,
        }
        Some(0)
    }

    unsafe fn goes_on(&self) {
        let (is_placed, at) = self.decides(|mind| (mind.run(), mind.b.at));
        if is_placed {
            let hpb = self.own.get().hpb;
            self.object.set_place(Matrix { c: at, ..Matrix::from_hpb(hpb.x, hpb.y, 0.0) });
        }
    }

    /// `Exec_Action`
    unsafe fn fights(&self) {
        if self.own.get().attack == Attack::Begins {
            self.says(sound::ATTACKS);
        }
        let Some(enemy) = self.enemy() else { return };
        let victim = game().life_of(enemy.address()).is_some_and(|life| life.is_alive()).then(|| enemy.position());
        let Some(dir) = self.bites(game().now(), self.object.position(), victim) else { return };
        if self.object.is_local() {
            let id = self.object.id();
            let power = self.spawn.get().bite;
            send_hit(enemy.id(), &Blow { who_id: id, weapon_id: id, dir, power, bone: 0, kind: kind::WOUND, ..Blow::NONE });
        }
    }

    /// `SelectAnimation`
    unsafe fn poses(&self) {
        let turned = &*self.links().turned;
        let pose = self.choose_pose(self.is_alive(), turned.now[0].get(), turned.wanted[0].get(), game().random());
        let own = self.own.get();
        if pose != own.pose {
            self.own.set(Own { pose, ..own });
            self.plays(self.poses.get()[pose as usize]);
        }
    }
}

impl Whole for Rat {
    const IS: u32 = is::WITHOUT_SHADOW;
    const WANTS: u32 = What::Reads.bit() | What::ReadsAgain.bit() | What::BeginsAgain.bit();

    unsafe fn new(thing: Me) -> Rat {
        let rat = Rat {
            thing,
            object: thing.object,
            links: Cell::default(),
            settings: Cell::default(),
            spawn: Cell::default(),
            own: Cell::new(Own::new()),
            states: RefCell::default(),
            path: Cell::new(null()),
            poses: Cell::default(),
            fall: Cell::new(Fall { impulse: 0.0, place: Vec3::ZERO, dir: Vec3::ZERO, kind: 0, mass: 0.0 }),
        };
        rat.begins();
        rat
    }

    unsafe fn does(it: *mut Self, deed: Deed) -> bool {
        let rat = &*it.cast_const();
        match deed.what {
            What::Comes => return rat.comes(deed),
            What::Exports => {
                Npc::of(rat.object).expect("it is one").tells(deed.packet());
                // How it lies as a thing was only sent to other computers.
                deed.packet().w_u8(0).expect("room for a rat");
            }
            What::Goes => {
                rat.thing.usual(deed);
                leaves(rat.me());
            }
            What::Hit => rat.is_hit(deed),
            What::Reads => rat.reads(deed),
            What::ReadsAgain => rat.reads_again(deed),
            What::BeginsAgain => {
                rat.thing.usual(deed);
                rat.begins();
                rat.wakes();
            }
            _ => return rat.thing.usual(deed),
        }
        true
    }
}

impl Rat {
    pub(crate) unsafe fn is_linked(&'static self, npc: &Npc) {
        npc.is_a(self);
        self.links.set(Some(Links::of(npc)));
    }
}

impl Nature for Rat {
    fn sort(&self) -> Sort {
        Sort::Other
    }

    /// The living of other teams, and everybody who is dead
    unsafe fn watches(&self, other: Object) -> bool {
        game().life_of(other.address()).is_some_and(|life| (*life.being).team != (*self.links().being).team || !life.is_alive())
    }

    unsafe fn takes(&self, _: &Npc, step: Step, _: u32, _: Option<Object>) -> Option<u32> {
        self.takes_step(step)
    }

    unsafe fn thinks(&self) {
        self.decides(|mind| mind.think(game().random()))
    }

    unsafe fn poses(&self) {
        Rat::poses(self)
    }

    unsafe fn leaning(&self, _: f32) -> f32 {
        self.leans().expect("Impossible RAT speed!")
    }
}

impl Rat {
    /// A hit
    pub(crate) unsafe fn feels(&self) {
        if (*self.links().being).level_death == 0 {
            self.says(sound::IS_HIT);
        }
    }
}
