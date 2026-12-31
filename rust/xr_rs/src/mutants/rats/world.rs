//! What a rat asks of the world around it, and has its body, its voice and its group do

use crate::scheduler::Planned;
use super::face::MOST;
use super::*;
use crate::common_npc::Npc;
use crate::crews::{self, choices::choose, crew_of, Crew};
use crate::game_sound::voices::{Delays, Lesson};
use crate::graphics::hands as models;
use crate::hit::kind;
use crate::items::bag::Carried;
use crate::items::carried::CAN_TAKE;
use crate::items::item::Item;
use crate::math::obb::Obb;
use crate::math::Matrix33;
use crate::physics::{hands, made};
use crate::whole::Deed;

impl Links {
    pub(super) unsafe fn of(npc: &Npc) -> Links {
        Links {
            being: npc.being,
            condition: npc.condition,
            zones: (*npc.movement).npc(),
            memory: npc.mind,
            present: npc.present,
            movement: npc.movement,
            turned: (*npc.movement).body().cast(),
            voice: npc.talker,
        }
    }
}

/// Less than a minute after a minute
pub(super) fn in_a_while() -> u32 {
    const MINUTE: u32 = 60_000;
    game().now().wrapping_add(game().random().rand_i_range(0, MINUTE as i32) as u32).wrapping_add(MINUTE)
}

impl Rat {
    fn place(&self) -> crews::Place {
        // SAFETY: it is there as long as the rat.
        let being = unsafe { &*self.links().being };
        [being.team, being.squad, being.group]
    }

    // ---- its group

    pub(super) unsafe fn leader(&self) -> Object {
        let [team, squad, _] = self.place();
        crews::ffi::xr_rs_crew_leader(team, squad).expect("a squad with a rat has a leader")
    }

    /// The leader, if that is a rat too
    pub(super) unsafe fn leading_rat<'a>(&self) -> Option<&'a Rat> {
        self.leader().whole::<Rat>().map(|rat| &*rat.cast_const())
    }

    pub(super) unsafe fn group(&self) -> &Group {
        &*(&raw const *crew_of(self.object)).cast()
    }

    /// So much more morale for those of it who live
    pub(super) unsafe fn encourages(&self, more: f32) {
        let crew: &Crew = crew_of(self.object);
        for &member in crew.members().iter().filter(|&&member| crews::is_alive(member)) {
            (*crews::being_at(member)).morale += more;
        }
    }

    /// Would the group win with that chance? What it has answered counts for so long (ms).
    pub(super) unsafe fn chooses(&self, luck: f32, for_time: u32) -> u32 {
        const FARTHEST: f32 = 30.0;
        const OF_ATTACK: u32 = 3;
        if crate::math::scalar::is_zero(luck, crate::math::EPS_S) {
            return 0;
        }
        let best = choose(self.object, self.place(), for_time, &[luck; 4], FARTHEST);
        if best < OF_ATTACK { mind::state::ATTACK_MELEE } else { mind::state::RETREAT }
    }

    // ---- what it knows of its enemy

    unsafe fn mind(&self) -> &Memory {
        &*self.links().memory
    }

    /// When it saw or heard of the enemy last
    pub(super) unsafe fn knew_enemy_at(&self) -> u32 {
        crate::npc_memory::ffi::xr_rs_npc_last_time(self.mind(), self.mind().shown.enemy.get())
    }

    pub(super) unsafe fn forgets_enemy(&self) {
        self.mind().enable(self.mind().shown.enemy.get(), false);
    }

    // ---- its voice

    pub(super) unsafe fn learns_sound(&self, id: usize, prefix: &CStr, bone: &CStr, [sound_type, priority, mask]: [u32; 3]) {
        (*self.links().voice).add(id as u32, &Lesson { prefix, max_count: MOST, sound_type, priority, mask, bone, is_speech: false });
    }

    /// `most`, `least`: how long it waits before, in milliseconds
    pub(super) unsafe fn cries(&self, sound: u32, most: u32, least: u32) {
        (*self.links().voice).say(sound, u32::MAX, &Delays { max_start: most, min_start: least, max_stop: 0, min_stop: 0 });
    }

    // ---- how it lives

    pub(super) unsafe fn usual_pace(&self) -> [u32; 2] {
        Planned::pace(self.object.planned())
    }

    pub(super) unsafe fn paces(&self, least: u32, most: u32) {
        Planned::set_pace(self.object.planned(), least, most);
    }

    /// `enable_movement(false)`: rats go by themselves.
    pub(super) unsafe fn stops_ways(&self) {
        (*self.links().movement).enable(false);
    }

    // ---- dead, it is a thing

    /// It falls as it was hit last.
    pub(super) unsafe fn gets_body(&self) {
        let object = self.object;
        let look = object.visual();
        if look.is_null() {
            return;
        }
        let fall = self.fall.get();
        let bones = models::bones(look.cast());
        let around = Obb { rotate: Matrix33::IDENTITY, translate: Vec3::new(0.0, 0.1, -0.15), halfsize: Vec3::new(0.1, 0.085, 0.25) };
        let shell = made::of_box(&around, fall.mass, models::material(bones, models::root(bones)));
        (*object.solid()).set_shell(shell);
        let place = object.place();
        hands::activate(shell, &place, &place);
        hands::belong_to(shell, object.holder());
        if !crate::math::scalar::is_zero(fall.impulse, crate::math::EPS_S) {
            hands::take_hit(shell, &fall.place, &fall.dir, fall.impulse, 0, fall.kind == kind::EXPLOSION);
        }
    }

    pub(super) unsafe fn lies_about(&self) {
        let object = self.object;
        if let Some(shell) = object.body().filter(|&shell| object.parent().is_none() && hands::is_active(shell)) {
            let mut place = object.place();
            hands::shown(shell, &mut place);
            object.set_place(place);
        }
        crate::game_object::body::has_frame(object);
    }

    /// `Useful`
    pub(super) unsafe fn is_useful(&self) -> bool {
        !self.is_alive() && Carried::of(self.object).is(CAN_TAKE)
    }

    pub(super) unsafe fn may_be_taken(&self, may: bool) {
        Carried::of(self.object).thing().set(CAN_TAKE, may);
    }

    pub(super) unsafe fn is_hit_as_thing(&self, deed: Deed) {
        let blow = deed.blow();
        Item::is_hit(Item::of(self.object).expect("a rat can be carried"), blow.power, blow.kind);
    }
}
