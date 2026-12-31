//! What other threads draw, for `r2_mt_render`: the level in the shadow maps of the sun and of lamps, and in the picture. They write
//! it down with a [`Recorder`], and the thread that draws hands it to the graphics card where it would have drawn it itself.
//!
//! Only the level: nothing in it moves or calls the game. Things, grass, sprites and all that is seen through stay with the thread
//! that draws, so that the pictures are the same.

use super::{card, kept, models, more_target, numbers, options};
use crate::graphics::backend::recorder::{Moment, Onto, Recorder, Recording};
use crate::graphics::frame::beside::Jobs;
use crate::graphics::frame::sun::MAPS;
use crate::graphics::lamp::Lamp;
use crate::graphics::passes::canvas::MoreTarget;
use crate::graphics::scene::shares::{Part, Queues};
use crate::graphics::scene::Scene;
use crate::graphics::settings::*;
use crate::math::Matrix;
use crate::workers::Group;
use core::ptr::null_mut;

/// With fewer packets the list itself costs more than drawing them.
const LEAST_IN_A_MAP: usize = 24;
const LEAST_IN_THE_PICTURE: usize = 256;
/// Every thread gets at least so many.
const LEAST_EACH: usize = 96;
/// So many threads draw the maps of lamps, beside the one that draws.
const FOR_LAMPS: usize = 2;

static LAMPS: Group = Group::new();
static LEVEL: Group = Group::new();

/// For any thread that needs its address
struct Of<T>(*mut T);
// SAFETY: whoever starts the thread waits for it, and nobody else touches it meanwhile.
unsafe impl<T> Send for Of<T> {}
impl<T> Of<T> {
    fn get(self) -> *mut T {
        self.0
    }
}

unsafe fn lend(shadows: bool) -> Option<Box<Recorder>> {
    Recorder::lend(&Moment { wind: models::wind_now(), numbers: numbers(), shadows })
}
/// All of a map, or a part of it: left, top, width and height
unsafe fn map(which: MoreTarget, part: Option<[f32; 4]>) -> Option<Onto> {
    let target = more_target(which).filter(|t| !t.is.depth.is_null())?;
    let [w, h] = target.size.map(|n| n as f32);
    Some(Onto { colours: [null_mut(); 4], depth: target.is.depth, part: part.unwrap_or([0.0, 0.0, w, h]) })
}
/// The solid level of a shadow map, by this thread. The scene is that of the map alone, and what is seen in it is known.
unsafe fn draw_map(s: *mut Scene, by: &mut Recorder, onto: &Onto, view: Matrix, project: Matrix) {
    let Some(queues) = Queues::take(s, LEAST_IN_A_MAP) else { return };
    let shares = queues.share_out(1);
    let list = queues.record(s, &shares[0], by, onto, &Some((view, project)), models::drawing);
    queues.drawn(s, shares, vec![list]);
}

/// Draws the maps of the sun as soon as it is known what they show.
pub(super) struct Sun {
    by: Box<Recorder>,
    onto: [Option<Onto>; MAPS],
}
impl Sun {
    /// `wanted`: whether the level is drawn into that map
    pub unsafe fn begin(wanted: [bool; MAPS]) -> Option<Box<Sun>> {
        if ps_r2_mt_render.get() == 0 || ps_r2_mt_render_sun_task.get() == 0 || wanted == [false; MAPS] {
            return None;
        }
        let own = [MoreTarget::SunShadows0, MoreTarget::SunShadows1, MoreTarget::SunShadows2];
        let mut onto = [None; MAPS];
        for i in (0..MAPS).filter(|&i| wanted[i]) {
            onto[i] = map(if options().ssfx.is_24 { own[i] } else { MoreTarget::LampShadows }, None);
        }
        Some(Box::new(Sun { by: lend(true)?, onto }))
    }
    /// On the other thread
    pub unsafe fn draw(&mut self, number: usize, s: *mut Scene, project: &Matrix) {
        if let Some(onto) = &self.onto[number] {
            draw_map(s, &mut self.by, onto, Matrix::IDENTITY, *project);
        }
    }
    pub fn end(self) {
        self.by.give_back();
    }
}

pub(in crate::graphics) fn draws_lamps() -> bool {
    ps_r2_mt_render.get() != 0 && ps_r2_mt_render_lights.get() != 0
}
/// Starts threads that draw maps of lamps. False: there are none. `jobs` stay until [`wait_for_lamps`].
pub(super) unsafe fn begin_lamps(jobs: &Jobs) -> bool {
    if !draws_lamps() {
        return false;
    }
    let Some(whole) = map(MoreTarget::LampShadows, None) else { return false };
    let mut some = false;
    for _ in 0..FOR_LAMPS.min(jobs.count()) {
        let Some(mut by) = lend(true) else { break };
        some = true;
        let jobs = Of((&raw const *jobs).cast_mut());
        let whole = Of(Box::into_raw(Box::new(whole)));
        LAMPS.start(move || {
            let whole = *Box::from_raw(whole.get());
            (*jobs.get()).work(|lamp| draw_lamp(lamp, &mut by, whole));
            by.give_back();
        });
    }
    some
}
unsafe fn draw_lamp(l: *mut Lamp, by: &mut Recorder, whole: Onto) {
    let map = &(*l).map;
    let part = [map.x, map.y, map.size, map.size].map(|n| n as f32);
    draw_map((*l).scene, by, &Onto { part, ..whole }, map.view, map.project);
}
pub(super) fn wait_for_lamps() {
    LAMPS.wait();
}

/// Others draw the solid level of the picture while this thread does `meanwhile`. Then the scene has what they have drawn, for the next
/// time it is drawn. False: nothing was done, not even that
pub(super) unsafe fn level_beside(s: *mut Scene, meanwhile: impl FnOnce()) -> bool {
    struct Share {
        by: Box<Recorder>,
        parts: Vec<Part>,
        list: Option<Recording>,
    }
    struct Wait;
    impl Drop for Wait {
        fn drop(&mut self) {
            LEVEL.wait();
        }
    }
    if ps_r2_mt_render.get() == 0 || ps_r2_mt_render_static.get() == 0 {
        return false;
    }
    let Some(queues) = Queues::take(s, LEAST_IN_THE_PICTURE) else { return false };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1).max(1));
    let most = (ps_r2_mt_render_static_workers.get().max(1) as usize).min(threads).min(queues.count() / LEAST_EACH);
    let recorders: Vec<_> = (0..most).map_while(|_| lend(false)).collect();
    if recorders.is_empty() {
        queues.give_back(s);
        return false;
    }
    let (colours, depth) = card().targets_now();
    let [w, h] = (*kept()).size.map(|n| n as f32);
    let onto = Onto { colours, depth, part: [0.0, 0.0, w, h] };
    let parts = queues.share_out(recorders.len());
    let mut shares: Vec<Share> = recorders.into_iter().zip(parts).map(|(by, parts)| Share { by, parts, list: None }).collect();
    {
        let _wait = Wait;
        for share in &mut shares {
            let (share, queues, onto, s) = (Of(&raw mut *share), Of((&raw const queues).cast_mut()), Of((&raw const onto).cast_mut()), Of(s));
            LEVEL.start(move || {
                let Share { by, parts, list } = &mut *share.get();
                *list = (*queues.get()).record(s.get(), parts, by, &*onto.get(), &None, models::drawing);
            });
        }
        meanwhile();
    }
    let (mut parts, mut lists) = (Vec::new(), Vec::new());
    for share in shares {
        share.by.give_back();
        parts.push(share.parts);
        lists.push(share.list);
    }
    queues.drawn(s, parts, lists);
    true
}
