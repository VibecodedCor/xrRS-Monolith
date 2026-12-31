//! The render targets and passes that scripts registered on the shader bus, and what became of them on the
//! graphics card. Port of these lists of `src/xrEngine/shader_bus.cpp`. Part of what the bus remembers
//! ([`crate::shader_bus_state`]).
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use std::ffi::{CStr, CString, c_char};
use std::ptr::null;

use crate::shader_bus::{Pass, extent, target_bytes};
use crate::shader_bus_lanes::Words;
use crate::shader_bus_state::text;

/// How many targets and passes there can be at a time
const TARGETS: usize = 16;
const PASSES: usize = 32;
/// The memory for all targets together, so that a script cannot take all of the card's
const TARGET_BUDGET: u64 = 1024 << 20;
/// What the target of the last frame is called: `ShaderBus::history_suffix`
const HISTORY_SUFFIX: &[u8] = b"_prev";
/// `ShaderBus::gpu_failed`
const FAILED: u32 = 2;

/// A text of C++, which knows none and an empty one
type Text = Option<CString>;

/// # Safety
/// `text` is null or ends with a 0.
unsafe fn kept(text: *const c_char) -> Text {
    (!text.is_null()).then(|| unsafe { CStr::from_ptr(text) }.into())
}

/// As a text that stays, so that nobody has to know when it changes here
fn given(words: &mut Words, text: &Text) -> *const c_char {
    text.as_ref().map_or(null(), |t| words.keep(t).as_ptr())
}

/// `XrRsBusTargetSpec`
#[repr(C)]
pub struct TargetSpec {
    pub(crate) id: *const c_char,
    pub(crate) owner: *const c_char,
    pub(crate) size: u32,
    pub(crate) sides: [u32; 2],
    pub(crate) format: u32,
    pub(crate) clear: [f32; 4],
    pub(crate) generation: u32,
    pub(crate) history: bool,
    pub(crate) mips: bool,
    pub(crate) released: bool,
}

/// `XrRsBusPassSpec`
#[repr(C)]
pub struct PassSpec {
    pub(crate) look: Pass,
    pub(crate) id: *const c_char,
    pub(crate) owner: *const c_char,
    /// Names in the shader and textures, as many as `look` says
    pub(crate) inputs: *const [*const c_char; 2],
    pub(crate) order: i32,
    pub(crate) indirect_row: u32,
    pub(crate) enables: u32,
    pub(crate) svp: bool,
    pub(crate) enabled: bool,
    pub(crate) released: bool,
}

/// `XrRsBusStatus`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct StatusOf {
    pub(crate) state: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) bytes: u32,
    pub(crate) fails: u32,
    pub(crate) reason: *const c_char,
}

/// What a target is. The colour as bits, so that it is the same only if they are.
#[derive(PartialEq)]
struct Picture {
    size: u32,
    sides: [u32; 2],
    format: u32,
    clear: [u32; 4],
    history: bool,
    mips: bool,
}

struct Target {
    id: CString,
    owner: CString,
    picture: Picture,
    released: bool,
    generation: u32,
}

/// What a pass does
#[derive(PartialEq)]
struct Work {
    ps: Text,
    cs: Text,
    outputs: Vec<Text>,
    inputs: Vec<[Text; 2]>,
    indirect: Text,
    indirect_row: u32,
    pingpong: Text,
    stage: u32,
    order: i32,
    blend: u32,
    group: [u32; 2],
    grid_size: u32,
    grid: [u32; 2],
    has_grid: bool,
    svp: bool,
    runs: u32,
    rect: [u32; 4],
}

struct PassKept {
    id: CString,
    owner: CString,
    work: Work,
    enabled: bool,
    released: bool,
    enables: u32,
}

struct Status {
    of: CString,
    now: StatusOf,
    reason: Text,
}

#[derive(Default)]
pub struct Specs {
    targets: Vec<Target>,
    passes: Vec<PassKept>,
    statuses: Vec<Status>,
    /// Goes up with every change
    pub(crate) serial: u32,
}

impl Picture {
    fn bytes(&self, screen: [u32; 2]) -> u64 {
        target_bytes(extent(self.size, screen, self.sides), self.format, self.history, self.mips)
    }
}

impl TargetSpec {
    fn picture(&self) -> Picture {
        let &TargetSpec { size, sides, format, history, mips, .. } = self;
        Picture { size, sides, format, clear: self.clear.map(f32::to_bits), history, mips }
    }
}

impl PassSpec {
    /// The inputs in the order of their names, so that it does not matter in which order a script gives them
    ///
    /// # Safety
    /// The texts are null or end with a 0, and there are as many inputs as it says.
    unsafe fn work(&self) -> Work {
        let look = &self.look;
        let inputs = if look.inputs == 0 { &[] } else { unsafe { std::slice::from_raw_parts(self.inputs, look.inputs as usize) } };
        let mut inputs: Vec<_> = inputs.iter().map(|names| names.map(|n| unsafe { kept(n) })).collect();
        inputs.sort_by(|a, b| a[0].cmp(&b[0]));
        let [ps, cs, indirect, pingpong] = [look.ps, look.cs, look.indirect, look.pingpong].map(|t| unsafe { kept(t) });
        Work {
            ps,
            cs,
            outputs: look.outputs.iter().take(look.output_count as usize).map(|&o| unsafe { kept(o) }).collect(),
            inputs,
            indirect,
            indirect_row: self.indirect_row,
            pingpong,
            stage: look.stage,
            order: self.order,
            blend: look.blend,
            group: look.group,
            grid_size: look.grid_size,
            grid: look.grid,
            has_grid: look.has_grid,
            svp: self.svp,
            runs: look.runs,
            rect: look.rect.map(f32::to_bits),
        }
    }
}

impl Specs {
    pub(crate) fn target(&self, id: &CStr) -> Option<usize> {
        self.targets.iter().position(|t| *t.id == *id)
    }

    pub(crate) fn pass(&self, id: &CStr) -> Option<usize> {
        self.passes.iter().position(|p| *p.id == *id)
    }

    /// Is there room for a target? 1: there are too many, 2: it takes too much memory
    fn target_room(&self, id: &CStr, picture: &Picture, screen: [u32; 2]) -> u32 {
        let (own, others): (Vec<_>, Vec<_>) = self.targets.iter().filter(|t| !t.released).partition(|t| *t.id == *id);
        let bytes = |targets: &[&Target]| targets.iter().map(|t| t.picture.bytes(screen)).sum::<u64>();
        let need = picture.bytes(screen);
        if others.len() >= TARGETS {
            1
        } else if need + bytes(&others) > TARGET_BUDGET && need > bytes(&own) {
            2 // one that does not grow is fine even if another screen made all of them too large
        } else {
            0
        }
    }

    fn keep_target(&mut self, id: &CStr, owner: &CStr, picture: Picture) {
        let at = self.target(id);
        let mut generation = 1;
        if let Some(at) = at {
            let known = &self.targets[at];
            if !known.released && known.picture == picture {
                return;
            }
            generation = known.generation.wrapping_add(1);
        }
        let target = Target { id: id.into(), owner: owner.into(), picture, released: false, generation };
        match at {
            Some(at) => self.targets[at] = target,
            None => self.targets.push(target),
        }
        self.target_changed(id);
    }

    /// The target and that of the last frame are not made yet
    fn target_changed(&mut self, id: &CStr) {
        let last = [id.to_bytes(), HISTORY_SUFFIX].concat();
        self.statuses.retain(|s| *s.of != *id && s.of.as_bytes() != last);
        self.serial = self.serial.wrapping_add(1);
    }

    /// Does nothing for a pass that is the same as before.
    fn keep_pass(&mut self, id: &CStr, owner: &CStr, work: Work) -> bool {
        let at = self.pass(id);
        let mut enables = 1;
        if let Some(at) = at {
            let known = &self.passes[at];
            if !known.released && known.work == work {
                return false;
            }
            enables = known.enables.wrapping_add(1);
        }
        let pass = PassKept { id: id.into(), owner: owner.into(), work, enabled: true, released: false, enables };
        match at {
            Some(at) => self.passes[at] = pass,
            None => self.passes.push(pass),
        }
        self.pass_changed(id);
        true
    }

    fn pass_changed(&mut self, id: &CStr) {
        self.statuses.retain(|s| *s.of != *id);
        self.serial = self.serial.wrapping_add(1);
    }

    pub(crate) fn enable(&mut self, id: &CStr, on: bool) -> bool {
        let Some(at) = self.pass(id).filter(|&at| !self.passes[at].released) else { return false };
        let pass = &mut self.passes[at];
        if pass.enabled != on {
            pass.enabled = on;
            pass.enables = pass.enables.wrapping_add(on as u32);
            self.serial = self.serial.wrapping_add(1);
        }
        true
    }

    fn status(&mut self, of: &CStr, now: StatusOf, reason: Text) {
        let at = self.statuses.iter().position(|s| *s.of == *of);
        let before = at.map_or(0, |at| self.statuses[at].now.fails);
        let now = StatusOf { fails: before.wrapping_add((now.state == FAILED) as u32), reason: null(), ..now };
        let status = Status { of: of.into(), now, reason };
        match at {
            Some(at) => self.statuses[at] = status,
            None => self.statuses.push(status),
        }
    }

    /// Is there room for a target? 1: there are too many, 2: they would take too much memory
    ///
    /// # Safety
    /// The texts of the target are null or end with a 0.
    pub(crate) unsafe fn room_for(&self, target: &TargetSpec, screen: [u32; 2]) -> u32 {
        self.target_room(unsafe { text(target.id) }, &target.picture(), screen)
    }

    /// Keeps a target that is new or not as it was.
    ///
    /// # Safety
    /// The texts of the target are null or end with a 0.
    pub(crate) unsafe fn keep(&mut self, target: &TargetSpec) {
        let (id, owner) = unsafe { (text(target.id), text(target.owner)) };
        self.keep_target(id, owner, target.picture());
    }

    /// False if there never was such a target.
    pub(crate) fn release_target(&mut self, id: &CStr) -> bool {
        let Some(at) = self.target(id) else { return false };
        if !std::mem::replace(&mut self.targets[at].released, true) {
            self.target_changed(id);
        }
        true
    }

    /// A target of the list, None behind the last
    pub(crate) fn target_at(&self, at: usize, words: &mut Words) -> Option<TargetSpec> {
        let target = self.targets.get(at)?;
        let &Picture { size, sides, format, clear, history, mips } = &target.picture;
        let (id, owner) = (words.keep(&target.id).as_ptr(), words.keep(&target.owner).as_ptr());
        let (generation, released) = (target.generation, target.released);
        Some(TargetSpec { id, owner, size, sides, format, clear: clear.map(f32::from_bits), generation, history, mips, released })
    }

    /// Is there room for a pass?
    pub(crate) fn room_for_pass(&self, id: &CStr) -> bool {
        self.passes.iter().filter(|p| !p.released && *p.id != *id).count() < PASSES
    }

    /// Keeps a pass that is new or not as it was, and tells so.
    ///
    /// # Safety
    /// The texts are null or end with a 0, and there are as many inputs as it says.
    pub(crate) unsafe fn keep_as_pass(&mut self, pass: &PassSpec) -> bool {
        let (id, owner, work) = unsafe { (text(pass.id), text(pass.owner), pass.work()) };
        self.keep_pass(id, owner, work)
    }

    /// False if there never was such a pass.
    pub(crate) fn release_pass(&mut self, id: &CStr) -> bool {
        let Some(at) = self.pass(id) else { return false };
        if !std::mem::replace(&mut self.passes[at].released, true) {
            self.pass_changed(id);
        }
        true
    }

    /// A pass of the list without the names of its inputs, None behind the last
    pub(crate) fn pass_at(&self, at: usize, words: &mut Words) -> Option<PassSpec> {
        let pass = self.passes.get(at)?;
        let work = &pass.work;
        let look = Pass {
            ps: given(words, &work.ps),
            cs: given(words, &work.cs),
            indirect: given(words, &work.indirect),
            pingpong: given(words, &work.pingpong),
            outputs: std::array::from_fn(|i| work.outputs.get(i).map_or(null(), |o| given(words, o))),
            output_count: work.outputs.len() as u32,
            stage: work.stage,
            inputs: work.inputs.len() as u32,
            slots: 0,
            blend: work.blend,
            group: work.group,
            grid_size: work.grid_size,
            grid: work.grid,
            runs: work.runs,
            rect: work.rect.map(f32::from_bits),
            has_grid: work.has_grid,
            empty_input: false,
        };
        Some(PassSpec {
            look,
            id: words.keep(&pass.id).as_ptr(),
            owner: words.keep(&pass.owner).as_ptr(),
            inputs: null(),
            order: work.order,
            indirect_row: work.indirect_row,
            enables: pass.enables,
            svp: work.svp,
            enabled: pass.enabled,
            released: pass.released,
        })
    }

    /// The names in the shader and the textures of the inputs of a pass
    pub(crate) fn inputs_at(&self, at: usize, words: &mut Words) -> Vec<[*const c_char; 2]> {
        let inputs = self.passes.get(at).map_or(&[][..], |p| &p.work.inputs);
        inputs.iter().map(|names| [given(words, &names[0]), given(words, &names[1])]).collect()
    }

    /// What compute passes of its owner do with a buffer: 1 if one writes it, 2 if one takes its size from it
    pub(crate) fn buffer_use(&self, id: &CStr, owner: &CStr) -> u32 {
        let is_id = |name: &Text| name.as_deref() == Some(id);
        self.passes.iter().filter(|p| !p.released && *p.owner == *owner).fold(0, |all, p| {
            let computes = p.work.cs.as_ref().is_some_and(|cs| !cs.is_empty());
            let writes = computes && p.work.outputs.len() == 1 && is_id(&p.work.outputs[0]);
            all | writes as u32 | (is_id(&p.work.indirect) as u32) << 1
        })
    }

    /// What became of a target or a pass on the graphics card. How often it failed is counted here.
    ///
    /// # Safety
    /// The reason is null or ends with a 0.
    pub(crate) unsafe fn set_status(&mut self, id: &CStr, status: &StatusOf) {
        self.status(id, *status, unsafe { kept(status.reason) })
    }

    pub(crate) fn status_of(&self, id: &CStr, words: &mut Words) -> Option<StatusOf> {
        let known = self.statuses.iter().find(|s| *s.of == *id)?;
        Some(StatusOf { reason: given(words, &known.reason), ..known.now })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: [u32; 2] = [1920, 1080];

    fn picture(side: u32) -> Picture {
        Picture { size: 3, sides: [side; 2], format: 7, clear: [0; 4], history: false, mips: false }
    }

    #[test]
    fn room_for_targets() {
        let mut specs = Specs::default();
        for id in [c"a", c"b", c"c", c"d"] {
            assert_eq!(specs.target_room(id, &picture(4096), SCREEN), 0);
            specs.keep_target(id, c"mod", picture(4096));
        }
        assert_eq!(specs.target_room(c"e", &picture(1), SCREEN), 2);
        assert_eq!(specs.target_room(c"a", &picture(4096), SCREEN), 0);
        for i in 0..12 {
            specs.keep_target(&CString::new(i.to_string()).unwrap(), c"mod", picture(1));
        }
        assert_eq!((specs.target_room(c"e", &picture(1), SCREEN), specs.target_room(c"a", &picture(1), SCREEN)), (1, 0));
    }

    #[test]
    fn a_target_changes() {
        let mut specs = Specs::default();
        specs.keep_target(c"a", c"mod", picture(8));
        let failed = StatusOf { state: FAILED, width: 0, height: 0, bytes: 0, fails: 9, reason: null() };
        specs.status(c"a_prev", failed, None);
        specs.status(c"a_prev", failed, None);
        assert_eq!(specs.statuses[0].now.fails, 2);
        specs.keep_target(c"a", c"mod", picture(8));
        assert_eq!((specs.serial, specs.targets[0].generation, specs.statuses.len()), (1, 1, 1));
        specs.keep_target(c"a", c"mod", picture(9));
        assert_eq!((specs.serial, specs.targets[0].generation, specs.statuses.len()), (2, 2, 0));
    }
}
