//! Where the lamps are: the tree of those that are on, and the room of each. The engine had them in `g_SpatialSpaceLights`, a list of
//! the kind that things are in.

use super::*;
use crate::math::EPS_L;
use crate::spatial::{fits, Body, Place, Tree};
use std::sync::{LazyLock, PoisonError, RwLock};

/// What a lamp is, as bits of a mask
const LAMP: u32 = 1;
/// Part of the light of the sky. It is never drawn.
const SKY: u32 = 2;

struct Lamps(Tree);
// SAFETY: the tree only reads the bodies of its lamps, which take themselves out before they go. As in the engine, a lamp may move
// meanwhile, and then the old numbers or the new ones are seen.
unsafe impl Send for Lamps {}
unsafe impl Sync for Lamps {}
static LAMPS: LazyLock<RwLock<Lamps>> = LazyLock::new(|| RwLock::new(Lamps(Tree::new())));

/// `ISpatial`: of one lamp
pub(super) struct Spot {
    /// Its sphere is `Lamp::bounds`.
    body: Body,
    /// Where it is in the tree, if it is on
    place: Option<Place>,
    /// Or [`NONE`]
    room: u32,
    /// For which place the room was looked for
    asked_at: Vec3,
}
impl Default for Spot {
    fn default() -> Self {
        Spot { body: Body { kind: LAMP, sphere: Sphere::new(Vec3::ZERO, 0.0) }, place: None, room: NONE, asked_at: Vec3::ZERO }
    }
}

/// The tree keeps addresses of these, so there is never a reference to a whole lamp here.
impl Lamp {
    pub(super) unsafe fn appear(l: *mut Lamp, on: bool) {
        let spot = &raw mut (*l).spot;
        if on == (*spot).place.is_some() {
            return;
        }
        let mut lamps = LAMPS.write().unwrap_or_else(PoisonError::into_inner);
        match (*spot).place.take() {
            Some(place) => _ = lamps.0.remove(place.node, l.cast()),
            None => (*spot).place = Some(lamps.0.insert(l.cast(), &raw const (*spot).body)),
        }
        (*spot).room = NONE;
    }
    /// It is somewhere else or reaches farther. The tree only needs to know if it is not where it was put any more.
    pub(super) unsafe fn stand(l: *mut Lamp, bounds: Sphere) {
        let spot = &raw mut (*l).spot;
        (*spot).body.sphere = bounds;
        let Some(place) = (*spot).place else { return };
        if fits(place.center, place.radius, bounds) {
            return;
        }
        let mut lamps = LAMPS.write().unwrap_or_else(PoisonError::into_inner);
        lamps.0.remove(place.node, l.cast());
        (*spot).place = Some(lamps.0.insert(l.cast(), &raw const (*spot).body));
    }
    pub(super) unsafe fn is_of_sky(l: *mut Lamp) {
        (*l).spot.body.kind = SKY;
    }

    /// `spatial_updatesector`: a lamp that has left all rooms keeps its last one.
    unsafe fn look_for_room(l: *mut Lamp) {
        let spot = &raw mut (*l).spot;
        let mut at = (*l).light.position;
        if !(at.x.is_finite() && at.y.is_finite() && at.z.is_finite()) {
            at = (*spot).asked_at;
        }
        if (*spot).room == NONE || !at.similar((*spot).asked_at, EPS_L) {
            let room = sector::at(at);
            if room != NONE {
                (*spot).room = room;
            }
        }
        (*spot).asked_at = at;
    }
    /// The room that it is in, or [`NONE`]
    pub(in crate::graphics) unsafe fn room(l: *mut Lamp) -> u32 {
        if (*l).spot.room == NONE {
            Self::look_for_room(l);
        }
        (*l).spot.room
    }
    /// The same, for where it is now
    pub(in crate::graphics) unsafe fn room_now(l: *mut Lamp) -> u32 {
        Self::look_for_room(l);
        (*l).spot.room
    }
    pub(super) unsafe fn share_room(side: *mut Lamp, whole: *mut Lamp) {
        (*side).spot.room = (*whole).spot.room;
    }
}

/// Those that can be drawn and that may show in the view. None goes before the picture is done.
pub(in crate::graphics) fn in_view(view: &Frustum) -> Vec<*mut Lamp> {
    let mut found = Vec::new();
    LAMPS.read().unwrap_or_else(PoisonError::into_inner).0.query_frustum(LAMP, view, &mut |l| found.push(l.cast()));
    found
}
/// The light of the sky within a box. It stays as long as the level.
pub(in crate::graphics) fn sky_around(center: Vec3, half: f32, mut each: impl FnMut(&Lamp)) {
    let lamps = LAMPS.read().unwrap_or_else(PoisonError::into_inner);
    lamps.0.query_box(0, SKY, center, Vec3::splat(half), &mut |l| {
        // SAFETY: a lamp takes itself out before it goes, and waits for this lock. That of the sky does not change.
        each(unsafe { &*l.cast::<Lamp>() })
    });
}
#[cfg(not(windows))]
impl Spot {
    pub(super) fn known(&self) -> (Body, bool, u32) {
        (self.body, self.place.is_some(), self.room)
    }
}
