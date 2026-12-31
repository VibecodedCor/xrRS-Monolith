//! How a controller turns its head: `bonesManipulation`, with the bones that it moves

use super::super::body::{turn_bone, Bone, BoneTimes, AXIS_X, AXIS_Y};
use super::super::powers::controller::HeadTurn;
use super::*;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The bones may be calculated in any thread.
pub(super) struct Neck(Mutex<State>);

struct State {
    times: BoneTimes,
    /// The spine and the head, each around two axes
    bones: Vec<Bone>,
}

impl Default for Neck {
    fn default() -> Self {
        Neck(Mutex::new(State { times: BoneTimes::NONE, bones: Vec::new() }))
    }
}

impl Neck {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// So far both together have turned to the side.
    pub fn turned(&self) -> f32 {
        let state = self.lock();
        // It has none before its model is there.
        [0, 2].into_iter().filter_map(|i| state.bones.get(i)).map(Bone::angle).fold(0.0, |all, angle| all + angle)
    }

    pub fn turn(&self, to: &HeadTurn) {
        const STAYS: u32 = 1000;
        let State { times, bones } = &mut *self.lock();
        for (i, target) in [(0, to.torso), (2, to.head)] {
            let whose = bones[i].whose();
            times.aim(bones, whose, AXIS_X, target, to.speed, STAYS);
        }
    }
}

/// It is called for each of the two bones when the model is calculated.
unsafe extern "C-unwind" fn turns(bone: *mut models::Instance) {
    let beast = Beast::of((*bone).callback_param());
    let now = game().now();
    let State { times, bones } = &mut *beast.neck.lock();
    if times.update(bones, bone.cast(), now) {
        let place = models::Instance::matrices(bone).0;
        for turned in bones.iter().filter(|it| it.whose() == bone.cast()) {
            *place = turn_bone(&*place, turned.axis(), turned.angle());
        }
    }
}

impl Beast {
    /// `assign_bones`
    pub(super) unsafe fn readies_neck(&self) {
        let model = bones(self.object);
        let ids = [c"bip01_spine", c"bip01_head"].map(|name| models::find(model, name.as_ptr()));
        let has_body = self.object.body().is_some(); // It has callbacks of its own.
        let bones = ids.into_iter().flat_map(|id| [AXIS_X, AXIS_Y].map(|axis| Bone::new(models::instance(model, id).cast(), axis)));
        *self.neck.lock() = State { times: BoneTimes::NONE, bones: bones.collect() };
        if !has_body {
            for id in ids {
                models::tie(model, id, models::CUSTOM, turns, self.ctx(), false);
            }
        }
    }
}
