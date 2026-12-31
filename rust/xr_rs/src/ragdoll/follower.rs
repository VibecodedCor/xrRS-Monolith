//! A shell that goes where the bones of somebody are who is alive, to push things out of the way. `physics_shell_animated`.

use crate::graphics::hands::{self as models, Bones};
use crate::object::Object;
use crate::physics::hands::{self as bodies, Shell};
use crate::physics::made;

/// How many times faster than usual the parts may be to follow the bones
const TIMES: f32 = 10.0;

pub(super) struct Follower(Shell);

impl Follower {
    /// # Safety
    /// The object has a model with bones, as long as it has this.
    pub unsafe fn new(object: Object) -> Follower {
        let shell = made::follower(object);
        bodies::to_bones(shell);
        bodies::collide(shell, false);
        bodies::be_animated(shell);
        Follower(shell)
    }

    /// Its parts are as fast as the bones: whatever they touch is pushed.
    pub unsafe fn push(&self, seconds: f32) {
        bodies::follow_bones(self.0, seconds, TIMES);
    }

    pub unsafe fn follow(&self, object: Object, model: Bones) {
        *bodies::frame(self.0) = object.place();
        models::calculate(model, false);
        bodies::to_bones(self.0);
    }

    pub fn shell(&self) -> Shell {
        self.0
    }
}

impl Drop for Follower {
    fn drop(&mut self) {
        // SAFETY: nobody else has it.
        unsafe { made::free(self.0) }
    }
}
