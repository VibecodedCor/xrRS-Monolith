//! The passes of mods: whether each can run, and running them. Ported from `rendertarget_phase_bus.cpp`.

use super::buffers::Buffers;
use super::host::{string, text, Engine, Host, LaneNow, Made, Now, PassSpec, Picture, Shader, Status, TargetSpec, NOTHING, OUTPUTS, WHOLE};
use super::targets::{make_mips, Targets};
use crate::graphics::blenders::bus::Pass as Drawing;
use crate::graphics::bus_passes::{groups, quad, refusal, Clock, Input, Refusal, MOST_GROUPS};
use crate::graphics::made_pictures::picture_ending;
use crate::math::Vec4;
use crate::shader_bus::extent;
use std::ffi::{CStr, CString};

/// `ShaderBus::pass_stage`
mod stage {
    pub const FRAME: u32 = 0;
    pub const GBUFFER: u32 = 1;
    pub const LIGHTING: u32 = 2;
    pub const SCENE: u32 = 3;
    pub const POST: u32 = 4;
    pub const COUNT: usize = 5;
}
const SCENE_COPY: &CStr = c"$user$bus_engine_scene_copy";

/// What `s_image` shows at a stage
fn image_name(at: u32) -> Option<&'static CStr> {
    match at {
        stage::SCENE => Some(SCENE_COPY),
        stage::POST => Some(c"$user$generic0"),
        _ => None,
    }
}
/// What passes draw into that write to the scene at a stage
fn scene(host: &Host, now: &Now, at: u32) -> Option<Picture> {
    let which = match at {
        stage::GBUFFER => Engine::Albedo,
        stage::LIGHTING => Engine::Light,
        stage::SCENE => Engine::Scene,
        stage::POST if now.msaa != 0 => Engine::Generic,
        stage::POST => Engine::Albedo,
        _ => return None,
    };
    Some(host.engine(which))
}

/// Why a pass cannot be
type Reason = Vec<u8>;
macro_rules! refuse {
    ($($part:expr),*) => { return Err([$(AsRef::<[u8]>::as_ref($part)),*].concat()) };
}

/// Where a pass writes to
#[derive(Clone, Copy, PartialEq)]
enum Into {
    /// Its own targets
    Targets,
    /// Rows, or with true single whole numbers
    Buffer(bool),
    Scene,
    /// The scene's picture of what shimmers
    Heat,
}
impl Into {
    fn is_scene(self) -> bool {
        matches!(self, Into::Scene | Into::Heat)
    }
}

/// Compute groups for so many pixels or rows
#[derive(Clone, Copy)]
enum Count {
    /// From a row of a buffer
    Indirect(u32),
    Grid(u32, [u32; 2]),
    /// All of what it writes
    Whole,
}
enum How {
    Compute { group: [u32; 2], count: Count, from: CString },
    Draw { rect: Vec4, pingpong: Option<CString> },
}

/// A pass that can run
struct Run {
    id: CString,
    owner: CString,
    outputs: Vec<CString>,
    how: How,
    into: Into,
    order: i32,
    runs: u32,
    enabled: bool,
    /// Also in the picture for the scope
    svp: bool,
    enables: u32,
    shader: Shader,
    reads_image: bool,
    /// Where a compute shader has its outputs
    places: [u32; OUTPUTS],
    /// Which outputs have smaller versions
    mips: [bool; OUTPUTS],
    clock: Clock,
    /// `pass_time` of the last run
    time: Vec4,
}

/// What a pass has got when it is allowed
struct Allowed {
    shader: Shader,
    reads_image: bool,
    into: Into,
    places: [u32; OUTPUTS],
    mips: [bool; OUTPUTS],
}

/// All that is wished for, for looking around
struct Wishes<'a> {
    host: &'static Host,
    now: &'a Now,
    made: &'a Targets,
    targets: &'a [TargetSpec],
    passes: &'a [PassSpec],
}
impl Wishes<'_> {
    unsafe fn target(&self, id: &CStr) -> Option<&TargetSpec> {
        self.targets.iter().find(|t| t.released == 0 && text(t.id) == id)
    }

    /// Before its shader is made. `lane` is the one of a compute shader's only output, `name` that of the shader.
    unsafe fn look(&self, p: &PassSpec, into: Into, lane: Option<&LaneNow>) -> Result<(), Reason> {
        let (compute, pingpong, owner) = (text(p.compute), text(p.pingpong), text(p.owner));
        let computes = !compute.is_empty();
        if computes && into.is_scene() {
            refuse!("compute passes cannot write the scene");
        }
        if into.is_scene() && p.stage == stage::LIGHTING && self.now.blends_light == 0 {
            refuse!("light passes cannot blend under -r4xx");
        }
        if !pingpong.is_empty() && into.is_scene() {
            refuse!("repeated pixel passes cannot write the scene");
        }
        if into == Into::Heat && self.now.msaa != 0 {
            refuse!("heat passes need MSAA off");
        }
        if let Some(file) = self.host.missing_shader(if computes { compute } else { text(p.pixel) }, computes) {
            refuse!("'", &file, "' is missing");
        }

        let outputs: Vec<&[u8]> = p.outputs().map(CStr::to_bytes).collect();
        for &[_, picture] in super::list(p.inputs, p.input_count) {
            let picture = text(picture).to_bytes();
            // Textures lose their endings, so the name does here too.
            let name = picture_ending(picture).map_or(picture, |at| &picture[..at]);
            let what = Input { stage: p.stage, writes_scene: into.is_scene(), writes_heat: into == Into::Heat };
            match refusal(name, &outputs, pingpong.to_bytes(), &what) {
                None => {}
                Some(Refusal::Scene) => refuse!("it reads the scene it writes through '", picture, "'"),
                Some(Refusal::Albedo) => refuse!("it reads its own output 'albedo'"),
                Some(Refusal::Heat) => refuse!("it reads its own output 'heat'"),
                Some(Refusal::Light) => refuse!("it reads its own output 'light'"),
                Some(Refusal::PingPong) => refuse!("it reads its pingpong target '", pingpong.to_bytes(), "'"),
                Some(Refusal::Output(i)) => refuse!("it reads its own output '", outputs[i], "'"),
            }
        }

        if into.is_scene() {
            return Ok(());
        }
        if let (Into::Buffer(_), Some(lane)) = (into, lane) {
            if text(lane.owner) != owner {
                refuse!("output '", outputs[0], "' is not a buffer lane of '", owner.to_bytes(), "'");
            }
            return Ok(());
        }
        if p.grid != 0 {
            refuse!("a grid, which only a compute pass into a buffer lane takes");
        }

        let mut first = None;
        for id in p.outputs() {
            let (Some(wish), Some(picture)) = (self.target(id).filter(|t| text(t.owner) == owner), self.made.picture(id)) else {
                refuse!("output '", id.to_bytes(), "' is not a target of '", owner.to_bytes(), "'");
            };
            let (_, first) = *first.get_or_insert((wish, picture));
            if picture.size != first.size {
                refuse!("its outputs differ in size");
            }
            if p.svp != 0 && wish.history != 0 {
                refuse!("svp passes cannot write history target '", id.to_bytes(), "'");
            }
        }
        let (false, Some((own, first))) = (pingpong.is_empty(), first) else { return Ok(()) };

        // They take turns, so they have to be alike.
        let (Some(wish), Some(picture)) = (self.target(pingpong).filter(|t| text(t.owner) == owner), self.made.picture(pingpong)) else {
            refuse!("pingpong '", pingpong.to_bytes(), "' is not a target of '", owner.to_bytes(), "'");
        };
        if picture.size != first.size || wish.format != own.format || (wish.mips != 0) != (own.mips != 0) {
            refuse!("pingpong '", pingpong.to_bytes(), "' differs from its output");
        }
        if p.svp != 0 && wish.history != 0 {
            refuse!("svp passes cannot write history target '", pingpong.to_bytes(), "'");
        }
        Ok(())
    }

    /// Makes its shader, and looks whether that fits what it writes to
    unsafe fn allow(&self, p: &PassSpec) -> Result<Allowed, Reason> {
        let compute = text(p.compute);
        let computes = !compute.is_empty();
        let only = if p.output_count == 1 { p.outputs().next() } else { None };
        let lane = only.filter(|_| computes).and_then(|id| self.host.lane_of(id));
        let mut into = match only.map(CStr::to_bytes) {
            Some(b"scene" | b"albedo" | b"light") => Into::Scene,
            Some(b"heat") => Into::Heat,
            _ if lane.as_ref().is_some_and(|l| l.buffer_rows != 0) => Into::Buffer(false),
            _ => Into::Targets,
        };
        self.look(p, into, lane.as_ref())?;

        let mut drawing = Drawing::new(p, image_name(p.stage), into.is_scene());
        let shader = Shader::new(self.host, &mut drawing, if computes { compute } else { text(p.pixel) });
        if let Some(reason) = drawing.refused() {
            refuse!(reason);
        }
        if computes && !shader.computes() {
            refuse!("its compute shader could not be created");
        }

        let output = |i: usize| p.outputs().nth(i).unwrap_or_default().to_bytes();
        if let (Into::Buffer(_), Some(lane)) = (into, &lane) {
            const RETURNS_WHOLE: u32 = 4;
            const RETURNS_FLOAT: u32 = 5;
            // The lane keeps its kind as long as the pass is there: nothing else may write to it.
            let is_whole = lane.kind == WHOLE;
            let written = drawing.written[0];
            if written.returns != if is_whole { RETURNS_WHOLE } else { RETURNS_FLOAT } {
                let (returns, holds) = if is_whole { ("float4", "uint4") } else { ("uint4", "float4") };
                refuse!("output '", output(0), "' returns ", returns, ", the lane holds ", holds);
            }
            // Whole numbers come as rows or one by one.
            let each = is_whole && written.components == 1;
            if written.components != 4 && !each {
                refuse!("output '", output(0), "' is not a RWBuffer<uint4>, RWBuffer<uint> or RWBuffer<float4>");
            }
            into = Into::Buffer(each);
        }
        if computes {
            const BUFFER: u32 = 1;
            const TEXTURE_2D: u32 = 4;
            let (dimension, name) = if matches!(into, Into::Buffer(_)) { (BUFFER, "RWBuffer") } else { (TEXTURE_2D, "RWTexture2D") };
            for (i, id) in p.outputs().enumerate() {
                if drawing.written[i].dimension != dimension {
                    refuse!("output '", id.to_bytes(), "' is not a ", name, " of the pass");
                }
            }
        }
        // A lane that a compute pass of the same mod writes keeps its kind. Others wait until they have whole numbers.
        let indirect = text(p.indirect);
        if !indirect.is_empty() && self.host.lane_of(indirect).is_some_and(|l| l.buffer_rows != 0 && l.kind != WHOLE) {
            let is_kept = self.passes.iter().any(|other| {
                other.released == 0 && !text(other.compute).is_empty() && other.output_count == 1 && other.outputs().next() == Some(indirect) && text(other.owner) == text(p.owner)
            });
            if is_kept {
                refuse!("indirect lane '", indirect.to_bytes(), "' holds float4 rows, the counts need uint4");
            }
        }
        let mut mips = [false; OUTPUTS];
        if into == Into::Targets {
            for (to, id) in mips.iter_mut().zip(p.outputs()) {
                *to = self.target(id).is_some_and(|t| t.mips != 0);
            }
        }
        let reads_image = drawing.reads_image != 0;
        if reads_image && scene(self.host, self.now, p.stage).is_some_and(|s| s.format != self.host.engine(Engine::Scene).format) {
            refuse!("s_image needs the scene and its copy in one format");
        }
        Ok(Allowed { shader, reads_image, into, places: drawing.written.map(|w| w.place), mips })
    }
}

#[derive(Default)]
pub struct Passes {
    stages: [Vec<Run>; stage::COUNT],
    made_for: Option<u32>,
    /// Seconds in which there were passes
    time: f64,
    /// For `s_image` of passes in the scene
    scene_copy: Option<Made>,
    /// Those that failed and how often they had been turned on, so that each is said once
    failed: Vec<(CString, u32)>,
}
impl Passes {
    pub fn is_current(&self, serial: u32) -> bool {
        self.made_for == Some(serial)
    }
    pub fn release(&mut self) {
        self.scene_copy = None;
        self.stages.iter_mut().for_each(Vec::clear);
        self.made_for = None;
    }

    /// Makes the lists anew
    ///
    /// # Safety
    /// All texts are strings.
    pub unsafe fn update(&mut self, host: &'static Host, now: &Now, made: &Targets, targets: &[TargetSpec], passes: &[PassSpec], serial: u32) {
        self.made_for = Some(serial);
        // The old shaders stay until the new ones are there, so that nothing is compiled twice.
        let old = core::mem::take(&mut self.stages);
        let failed = core::mem::take(&mut self.failed);
        let wishes = Wishes { host, now, made, targets, passes };

        for p in passes.iter().filter(|p| p.released == 0) {
            let id = text(p.id);
            let allowed = match wishes.allow(p) {
                Ok(allowed) => allowed,
                Err(reason) => {
                    let what = (id.to_owned(), p.enables);
                    if !failed.contains(&what) {
                        host.log(&[b"! [SHADER-BUS] pass '", id.to_bytes(), b"' failed, ", &reason]);
                    }
                    self.failed.push(what);
                    let reason = string(&[&reason]);
                    host.set_status(id, &Status { reason: reason.as_ptr(), ..Status::only(Status::FAILED) });
                    continue;
                }
            };
            host.set_status(id, &Status::only(if p.enabled != 0 { Status::READY } else { Status::OFF }));

            let before = &old[p.stage as usize];
            let indirect = text(p.indirect);
            self.stages[p.stage as usize].push(Run {
                id: id.to_owned(),
                owner: text(p.owner).to_owned(),
                outputs: p.outputs().map(CStr::to_owned).collect(),
                how: if text(p.compute).is_empty() {
                    How::Draw { rect: p.rect, pingpong: Some(text(p.pingpong).to_owned()).filter(|t| !t.is_empty()) }
                } else {
                    let count = if !indirect.is_empty() {
                        Count::Indirect(p.indirect_row)
                    } else if p.grid != 0 {
                        Count::Grid(p.grid_size, p.grid_fixed)
                    } else {
                        Count::Whole
                    };
                    How::Compute { group: p.group, count, from: indirect.to_owned() }
                },
                into: allowed.into,
                order: p.order,
                runs: p.runs,
                enabled: p.enabled != 0,
                svp: p.svp != 0,
                enables: p.enables,
                shader: allowed.shader,
                reads_image: allowed.reads_image,
                places: allowed.places,
                mips: allowed.mips,
                clock: before.iter().rfind(|r| r.id.as_c_str() == id).map(|r| r.clock).unwrap_or_default(),
                time: Vec4::new(0.0, 0.0, 0.0, 0.0),
            });
        }

        // The copy of the scene is only there while a pass reads it.
        if !self.stages[stage::SCENE as usize].iter().any(|r| r.reads_image) {
            self.scene_copy = None;
        } else if self.scene_copy.is_none() {
            let scene = host.engine(Engine::Scene);
            self.scene_copy = Some(Made::new(host, SCENE_COPY, scene.size, scene.format, false, false));
        }
        for runs in &mut self.stages {
            runs.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.owner.cmp(&b.owner)).then_with(|| a.id.cmp(&b.id)));
        }
    }

    /// Before a stage. Whether it has passes.
    pub fn begin(&mut self, now: &Now, at: u32) -> bool {
        if at == stage::FRAME && self.stages.iter().any(|s| !s.is_empty()) {
            self.time += now.time as f64;
        }
        !self.stages[at as usize].is_empty()
    }

    pub fn run(&mut self, host: &Host, now: &Now, at: u32, targets: &mut Targets, buffers: &Buffers) {
        let scene = scene(host, now, at);
        let bound = host.bound();
        let (viewports, viewport) = now.viewport();
        let mut stage = Stage { host, now, targets, buffers, time: self.time };

        for run in &mut self.stages[at as usize] {
            if !run.enabled || (now.second != 0 && !run.svp) {
                continue;
            }
            if let (true, Some(scene)) = (run.reads_image, scene) {
                let copy = match &self.scene_copy {
                    Some(copy) if at == stage::SCENE => copy.is,
                    _ => host.engine(Engine::Scene),
                };
                (host.set_target)(0, NOTHING);
                host.unbind(copy.texture);
                now.copy(copy.surface, scene.surface);
            }
            if matches!(run.how, How::Compute { .. }) {
                stage.compute(run);
            } else {
                stage.draw(run, scene);
            }
        }

        for (i, &target) in (0..).zip(&bound[..OUTPUTS]) {
            (host.set_target)(i, target);
        }
        (host.set_depth)(bound[OUTPUTS]);
        now.card.set_viewport(viewports, &viewport);
    }
}

/// While the passes of a stage run
struct Stage<'a> {
    host: &'a Host,
    now: &'a Now,
    targets: &'a mut Targets,
    buffers: &'a Buffers,
    time: f64,
}
impl Stage<'_> {
    /// Counts this run and tells the shader how long the last one was ago. Scripts hear of the first in a frame.
    fn count(&self, run: &mut Run, is_first: bool) {
        let output = run.outputs.first().map_or(c"", |o| o.as_c_str());
        let clears = if run.into.is_scene() { 0 } else { self.targets.clears(output).or_else(|| self.buffers.creates(output)).unwrap_or(0) };
        let time = run.clock.run(self.time, self.now.frame, clears, run.enables, self.now.time);
        if is_first {
            self.host.note_time(&run.id, &time, self.now.frame);
        }
        run.time = time;
    }
    fn make_mips(&self, run: &Run, outputs: &[Option<Picture>; OUTPUTS]) {
        for (picture, _) in outputs.iter().zip(run.mips).filter(|(_, has_mips)| *has_mips) {
            if let Some(picture) = picture {
                make_mips(self.host, self.now, picture);
            }
        }
    }
    /// Its own targets, with the pictures of the last frame kept
    fn own_targets(&mut self, run: &Run, mut each: impl FnMut(&Picture)) -> [Option<Picture>; OUTPUTS] {
        let mut out = [None; OUTPUTS];
        for (to, id) in out.iter_mut().zip(&run.outputs) {
            self.targets.keep(self.host, self.now, id);
            *to = self.targets.picture(id);
            to.iter().for_each(&mut each);
        }
        out
    }

    fn compute(&mut self, run: &mut Run) {
        let (host, now) = (self.host, self.now);
        let How::Compute { group, count, ref from } = run.how else { return };
        // Without its buffer, or with more groups than there can be, it waits.
        let rows = match run.into {
            Into::Buffer(each) => {
                let Some(rows) = self.buffers.rows(&run.outputs[0], each) else { return };
                if matches!(count, Count::Whole) && groups(rows.count, group[0]) > MOST_GROUPS {
                    return;
                }
                Some(rows)
            }
            _ => None,
        };
        let from = match count {
            Count::Indirect(row) => {
                let Some(buffer) = self.buffers.counts(host, from, &run.owner, row) else { return };
                Some((buffer, row * 16))
            }
            _ => None,
        };

        host.no_targets();
        (host.set_depth)(NOTHING);
        (host.no_compute_pictures)();
        let outputs = match &rows {
            Some(rows) => {
                host.unbind(rows.texture);
                [None; OUTPUTS]
            }
            None => self.own_targets(run, |picture| host.unbind(picture.texture)),
        };

        self.count(run, true);
        (host.compute_shader)(run.shader.is);
        (host.pass_time)(&run.time);
        let written = |i: usize| rows.as_ref().map(|r| r.view).or(outputs[i].map(|p| p.written)).unwrap_or(NOTHING);
        for i in 0..run.outputs.len() {
            now.set_written(run.places[i], written(i));
        }
        let size = match (count, &rows, outputs[0]) {
            (Count::Grid(kind, fixed), ..) => extent(kind, now.screen, fixed),
            (_, Some(rows), _) => [rows.count, 1],
            (_, _, Some(picture)) => picture.size,
            _ => [0; 2],
        };
        // Rows come in one line of groups.
        let high = if rows.is_some() && !matches!(count, Count::Grid(..)) { 1 } else { group[1] };
        // Each time sees what the one before wrote.
        for k in 0..run.runs {
            if k > 0 {
                self.count(run, false);
                (host.pass_time)(&run.time);
            }
            match from {
                Some((buffer, at)) => (host.compute_from)(buffer, at),
                None => (host.compute)(groups(size[0], group[0]), groups(size[1], high)),
            }
        }
        for i in 0..run.outputs.len() {
            now.set_written(run.places[i], NOTHING);
        }
        (host.no_compute_pictures)();
        self.make_mips(run, &outputs);
    }

    fn draw(&mut self, run: &mut Run, scene: Option<Picture>) {
        let (host, now) = (self.host, self.now);
        let mut outputs = match run.into {
            Into::Heat => [Some(host.engine(Engine::Heat)), None, None, None],
            Into::Scene => [scene, None, None, None],
            _ => self.own_targets(run, |_| {}),
        };
        let How::Draw { rect, ref pingpong } = run.how else { return };
        // It takes turns with its output. If their number is odd, it starts as a copy of that.
        let own = outputs[0];
        let mut other = None;
        if let Some(id) = pingpong {
            self.targets.keep(host, now, id);
            let (Some(partner), Some(own)) = (self.targets.picture(id), own) else { return };
            if run.runs & 1 != 0 {
                (host.set_target)(0, NOTHING);
                host.unbind(partner.texture);
                now.copy(partner.surface, own.surface);
            }
            other = Some(partner);
        }
        let set_targets = |outputs: &[Option<Picture>; OUTPUTS], unbind: bool| {
            for (i, output) in (0..).zip(outputs) {
                if let (true, Some(output)) = (unbind, output) {
                    host.unbind(output.texture);
                }
                (host.set_target)(i, output.map_or(NOTHING, |o| o.target));
            }
        };
        set_targets(&outputs, true);
        (host.set_depth)(NOTHING);
        let [w, h] = own.map_or(now.screen, |o| o.size);
        now.card.set_viewport(1, &[0.0, 0.0, w as f32, h as f32, 0.0, 1.0]);

        self.count(run, true);
        (host.corners)(&quad(&rect, now.screen[0] as f32, now.screen[1] as f32));
        for k in 0..run.runs {
            // The last one always goes into its output, with the first element.
            let element = if other.is_some() { (run.runs - 1 - k) & 1 } else { 0 };
            if other.is_some() {
                outputs[0] = if element != 0 { other } else { own };
                outputs[0].iter().for_each(|o| host.unbind(o.texture));
            }
            if other.is_some() || k > 0 {
                set_targets(&outputs, false);
            }
            if k > 0 {
                self.count(run, false);
            }
            (host.element)(run.shader.is, element);
            (host.pass_time)(&run.time);
            (host.draw)();
            if run.mips.contains(&true) {
                host.no_targets();
                self.make_mips(run, &outputs);
            }
        }
    }
}
