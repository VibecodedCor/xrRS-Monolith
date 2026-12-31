//! What A-Life gets to know of what happens on the level, and what the level orders it to do: `game_sv_Single`

use super::*;
use crate::alife::life::List;
use crate::entities::fields::ALifeObjectFields;
use crate::entities::kinds::Kind;
use crate::math::Vec3;
use crate::the_level;

// SAFETY of the calls of A-Life here: it is there, and nothing of it is borrowed.
impl Server {
    fn make_known(&self, e: Entity) {
        unsafe { world::xr_rs_world_make_known(e.address()) }
    }

    fn knows(&self, id: u16) -> bool {
        self.life().is_some_and(|life| !life.objects.face(id).is_null())
    }

    /// `OnCreate`: something was made while the level runs. A-Life gets it too, unless somebody has it who keeps nothing.
    pub(super) fn created(&self, e: Entity) {
        let all = e.of::<AbstractFields>();
        let Some(life) = self.life() else { return };
        if !all.alife_control || !e.is(Kind::ALifeObject) {
            return;
        }
        e.of::<ALifeObjectFields>().online = true;
        // SAFETY: A-Life's objects live, and nothing else is done meanwhile.
        let keeps = |id| unsafe { life.entity(id) }.is_some_and(|who| who.is(Kind::ALifeTraderAbstract) || who.is(Kind::ALifeInventoryBox));
        if all.id_parent == NOBODY || keeps(all.id_parent) {
            self.make_known(e);
        } else {
            all.alife_control = false;
        }
    }

    fn are_alifes(&self, he: Entity, thing: Entity) -> bool {
        self.life().is_some() && thing.is(Kind::ALifeInventoryItem) && he.is(Kind::ALifeDynamicObject)
    }

    fn lies_on_level(&self, thing: Entity) -> bool {
        self.life().is_some_and(|life| life.is_on_level(thing.of::<AbstractFields>().id))
    }

    /// `OnTouch`: he takes a thing. The game always lets him.
    pub(super) fn touched(&self, he: Entity, thing: Entity) {
        let [his_id, its_id] = [he, thing].map(|e| e.of::<AbstractFields>().id);
        if self.are_alifes(he, thing) && self.lies_on_level(thing) && self.knows(his_id) && self.knows(its_id) {
            unsafe { (*world::life()).remove(List::Level, its_id) }; // it goes with him
        }
    }

    /// `OnDetach`: he drops it.
    pub(super) fn dropped(&self, he: Entity, thing: Entity) {
        if !self.are_alifes(he, thing) {
            return;
        }
        let its = thing.of::<AbstractFields>();
        if !self.knows(its.id) {
            // A-Life gets to know it where he is.
            let parent = core::mem::replace(&mut its.id_parent, NOBODY);
            let (to, from) = (thing.of::<ALifeObjectFields>(), he.of::<ALifeObjectFields>());
            (to.node_id, to.graph_id, to.online) = (from.node_id, from.graph_id, true);
            its.alife_control = true;
            self.make_known(thing);
            thing.of::<AbstractFields>().id_parent = parent;
        } else if self.knows(he.of::<AbstractFields>().id) && !self.lies_on_level(thing) {
            unsafe { world::xr_rs_world_dropped(he.address(), thing.address()) };
        }
    }

    // ---- orders. Without A-Life they do nothing ----

    pub(super) fn set_switch_distance(&self, p: &mut NetPacket) {
        if self.life().is_some() {
            let distance = self.ok(p.r_float());
            unsafe { (*world::life()).set_switch_distance(distance) }
        }
    }

    /// Does the level have to go?
    pub(super) fn change_level(&self, goal: &mut NetPacket) -> bool {
        self.life().is_none() || unsafe { world::xr_rs_world_change_level(goal) }
    }

    /// The level says first how everything is.
    pub(super) fn save_game(&self, p: &mut NetPacket) {
        if self.life().is_none() {
            return;
        }
        the_level::tell_states();
        the_level::tell_saved_states();
        let name = CString::new(self.ok(p.r_string_z())).unwrap_or_default();
        unsafe { world::xr_rs_world_save(name.as_ptr()) }
    }

    /// Chooses it for the next start of the level.
    pub(super) fn load_game(&self, p: &mut NetPacket) {
        if self.life().is_some() {
            let name = CString::new(self.ok(p.r_string_z())).unwrap_or_default();
            unsafe { world::xr_rs_world_choose_saved(name.as_ptr(), true) };
        }
    }

    pub(super) fn teleport(&self, p: &mut NetPacket, id: u16) {
        if self.life().is_some() {
            let (place, vertex, at) = (self.ok(p.r_u16()), self.ok(p.r_u32()), self.ok(p.r_vec3()));
            unsafe { world::xr_rs_world_teleport(id, place, vertex, &Vec3::new(at[0], at[1], at[2])) }
        }
    }

    /// He has to stay in a zone or keep out of it, or need not any more.
    pub(super) fn restrict(&self, p: &mut NetPacket, id: u16, adds: bool) {
        if self.life().is_some() {
            let (zone, kind) = (self.ok(p.r_u16()), self.ok(p.r_s32()));
            unsafe { world::xr_rs_world_restrict(adds, id, zone, kind) }
        }
    }

    pub(super) fn remove_restrictions(&self, p: &mut NetPacket, id: u16) {
        if self.life().is_some() {
            let kind = self.ok(p.r_s32());
            unsafe { world::xr_rs_world_remove_restrictions(id, kind) }
        }
    }
}
