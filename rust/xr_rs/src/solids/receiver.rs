//! Bones that feel what they run into: `CPHCollisionDamageReceiver`. The model says which ones do, and how much it hurts there.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::{bones, of_model, sect, strike, Solid, NO_BONE};
use crate::graphics::hands as models;
use crate::num::atof;
use crate::physics::made;
use super::world::Struck;
use crate::world_things::xr_rs_thing_collides;
use core::mem::size_of;

/// `XrRsReceiver`
#[repr(C)]
#[derive(Default)]
pub struct Receiver {
    bones: Vec<(u16, f32)>,
}

const _: () = assert!(size_of::<Receiver>() == 24);

impl Receiver {
    /// `Init`, once it has a shell
    pub unsafe fn listen(&mut self, s: *mut Solid) {
        let Some(lines) = sect(of_model(s), c"collision_damage") else { return };
        for line in lines.lines() {
            let bone = models::find(bones(s), line.first.c_text());
            assert!(bone != NO_BONE, "Wrong bone name {}", super::said(line.first));
            assert!(self.of(bone).is_none(), "duplicate bone! {}", super::said(line.first));
            self.bones.push((bone, atof(line.second.text()) as f32));
            made::feel((*s).shell, bone);
        }
    }

    pub fn forget(&mut self) {
        self.bones.clear();
    }

    fn of(&self, bone: u16) -> Option<f32> {
        self.bones.iter().find(|one| one.0 == bone).map(|one| one.1)
    }

    /// `CollisionHit`: everybody hears of it if it is hard enough.
    pub unsafe fn struck(&self, s: *mut Solid, bone: u16, by: &Struck) {
        let Some(factor) = self.of(bone) else { return };
        let mut power = by.power;
        if xr_rs_thing_collides(&mut power, factor) {
            strike(s, *by.dir, *by.at, power, bone, by.source);
        }
    }
}
