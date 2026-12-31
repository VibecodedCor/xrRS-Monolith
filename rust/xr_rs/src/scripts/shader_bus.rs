//! What scripts do with the shader bus: the module `shader_bus`. Port of `src/xrGame/shader_bus_script.cpp`.
//!
//! The bus itself is [`crate::shader_bus_lanes`]. What of it is a table for scripts is copied while the bus is locked and
//! given to Lua behind that, because Lua may clean up just then, and objects of the game that go tell the bus.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::bind::offer::{free, offer_in, Answer, Any, Argument, Known, Pointer, Text, With};
use super::lua::{lua, Called, State, BOOLEAN, NIL, NUMBER, STRING, TABLE, USERDATA};
use super::objects;
use super::particles::Particles;
use super::player::Attachment;
use super::records::GameObject;
use crate::{crash, engine_device};
use crate::shader_bus::Pass;
use crate::shader_bus_ffi::*;
use crate::shader_bus_lanes::{raw, ConsoleValue, Lane, Raw, Role, Word};
use crate::shader_bus_specs::{PassSpec, StatusOf, TargetSpec};
use crate::shader_bus_state::{text, Bus, Object};
use core::ffi::{c_char, c_int, CStr};
use core::mem::{zeroed, MaybeUninit};
use core::ptr::{null, null_mut};
use std::ffi::CString;

/// The version of all this, for scripts that ask
const VERSION: f64 = 8.0;

fn bus() -> &'static SharedBus {
    game()
}

/// `ShaderBus::max_rows`
const ROWS: usize = 4096;
/// `ShaderBus::size_fixed`
const FIXED: u32 = 3;
const UINTS: u8 = 1;
const SIZES: [&CStr; 3] = [c"screen", c"half", c"quarter"];
const FORMATS: [&CStr; 8] = [c"rgba8", c"rgb10a2", c"r11g11b10f", c"rg16f", c"r16f", c"r32f", c"rgba16f", c"rgba32f"];
const STAGES: [&CStr; 5] = [c"frame", c"gbuffer", c"lighting", c"scene", c"post"];
const BLENDS: [&CStr; 3] = [c"none", c"add", c"alpha"];
const STATES: [&CStr; 5] = [c"pending", c"ready", c"failed", c"released", c"off"];
const READBACK_STATES: [&CStr; 4] = [c"none", c"ok", c"refused", c"lost"];
/// Commands that are older than the bus and do the same
const LEGACY: [&CStr; 12] = [
    c"shader_param_1",
    c"shader_param_2",
    c"shader_param_3",
    c"shader_param_4",
    c"shader_param_5",
    c"shader_param_6",
    c"shader_param_7",
    c"shader_param_8",
    c"s3ds_param_1",
    c"s3ds_param_2",
    c"s3ds_param_3",
    c"s3ds_param_4",
];

const NO_ROWS: &CStr = c"a first row that is not a whole number from 0 or rows that are not an array of rows";
const NO_UINT: &CStr = c"a value that is not an unsigned 32 bit integer";
const NO_BLOCK: &CStr = c"a readback block size that is not a whole number";
const NO_ROW: &CStr = c"a readback row that is not a whole number";
const NO_BUFFER: &CStr = c"a buffer size that is not a whole number";
const NO_FIELD: &CStr = c"a spec field that is not valid";

/// A whole number from 0 that fits
fn whole(x: f64) -> Option<u32> {
    ((0.0..=4_294_967_295.0).contains(&x) && x == x.floor()).then_some(x as u32)
}

// ---- answers ----

/// Whether there is something, and the numbers of it
struct Found<const N: usize>(bool, [f64; N]);

impl<const N: usize> Answer for Found<N> {
    unsafe fn give(self, l: *mut State) -> c_int {
        self.0.give(l);
        for number in self.1 {
            number.give(l);
        }
        N as c_int + 1
    }
}

/// Zeros if there is nothing
fn found<const N: usize>(numbers: Option<[f64; N]>) -> Found<N> {
    Found(numbers.is_some(), numbers.unwrap_or([0.0; N]))
}

fn floats(value: Raw) -> [f64; 4] {
    value.map(|v| f64::from(f32::from_bits(v)))
}

fn uints(value: Raw) -> [f64; 4] {
    value.map(f64::from)
}

fn numbers(value: Raw, kind: u8) -> [f64; 4] {
    if kind == UINTS {
        uints(value)
    } else {
        floats(value)
    }
}

/// One more number behind the four
fn and([x, y, z, w]: [f64; 4], last: u32) -> [f64; 5] {
    [x, y, z, w, f64::from(last)]
}

/// The token of who may write, nil for none
fn token(token: u32) -> Option<f64> {
    (token != 0).then_some(f64::from(token))
}

/// What a table for scripts holds. Its texts stay as long as the bus.
enum Cell {
    Text(*const c_char),
    Number(f64),
    Flag(bool),
    Table(Table),
}

impl From<&'static CStr> for Cell {
    fn from(text: &'static CStr) -> Self {
        Self::Text(text.as_ptr())
    }
}
impl From<Word> for Cell {
    fn from(word: Word) -> Self {
        Self::Text(word.as_ptr())
    }
}
impl From<f64> for Cell {
    fn from(number: f64) -> Self {
        Self::Number(number)
    }
}
impl From<u32> for Cell {
    fn from(number: u32) -> Self {
        Self::Number(f64::from(number))
    }
}
impl From<bool> for Cell {
    fn from(on: bool) -> Self {
        Self::Flag(on)
    }
}
impl From<Table> for Cell {
    fn from(table: Table) -> Self {
        Self::Table(table)
    }
}

/// A table for scripts, in the order in which it is filled, since that is the one that `pairs` has
#[derive(Default)]
struct Table(Vec<(*const c_char, Cell)>);

impl Table {
    fn set(&mut self, name: &'static CStr, cell: impl Into<Cell>) {
        self.0.push((name.as_ptr(), cell.into()));
    }

    /// Behind the last one, counted from 1
    fn add(&mut self, cell: impl Into<Cell>) {
        self.0.push((null(), cell.into()));
    }

    fn list(cells: impl IntoIterator<Item = impl Into<Cell>>) -> Self {
        Self(cells.into_iter().map(|cell| (null(), cell.into())).collect())
    }

    unsafe fn push(&self, l: *mut State) {
        let lua = lua();
        (lua.createtable)(l, 0, 0);
        let mut last = 0.0;
        for (name, cell) in &self.0 {
            if name.is_null() {
                last += 1.0;
                (lua.pushnumber)(l, last);
            } else {
                (lua.pushstring)(l, *name);
            }
            match cell {
                Cell::Text(text) => (lua.pushstring)(l, *text),
                Cell::Number(number) => (lua.pushnumber)(l, *number),
                Cell::Flag(on) => (lua.pushboolean)(l, *on as c_int),
                Cell::Table(table) => table.push(l),
            }
            (lua.rawset)(l, -3);
        }
    }
}

impl Answer for Table {
    unsafe fn give(self, l: *mut State) -> c_int {
        self.push(l);
        1
    }
}

// ---- who has a lane ----

/// The script that calls, for who looks for the owner of a lane
struct Source(Called);

impl Source {
    unsafe fn of(l: *mut State) -> Self {
        let mut called: Called = zeroed();
        let mut level = 0;
        while (lua().getstack)(l, level, &mut called) != 0 {
            if (lua().getinfo)(l, c"S".as_ptr(), &mut called) == 0 {
                break;
            }
            if !called.what.is_null() && CStr::from_ptr(called.what) != c"C" {
                return Self(called);
            }
            level += 1;
        }
        called.short_source[0] = b'?' as c_char;
        called.short_source[1] = 0;
        Self(called)
    }

    fn texts(&self, [id, owner, description]: [Text; 3]) -> Texts {
        Texts { id: id.0, owner: owner.0, description: description.0, source: self.0.short_source.as_ptr() }
    }
}

/// `XrRsBusHow`
const MUST: u32 = 0;
const TRY: u32 = 2;
const SHARE: u32 = 3;

unsafe fn register(l: *mut State, by: [Text; 3], how: u32) -> Option<f64> {
    let source = Source::of(l);
    let texts = source.texts(by);
    let taken = xr_rs_sb_register(bus(), &texts, how);
    if taken == 0 && how == MUST {
        let why = xr_rs_sb_taken(bus(), &texts);
        if !why.is_null() {
            crash::fatal(text(why).to_bytes());
        }
    }
    token(taken)
}

/// Says which field of a target or a pass is wrong.
unsafe fn refuse_spec(what: &str, id: Text, field: &str) -> Option<f64> {
    xr_rs_sb_note_refusal(bus(), id.0, NO_FIELD.as_ptr());
    let id = text(id.0).to_bytes();
    let line = [b"! [SHADER-BUS] ", what.as_bytes(), b" '", id, b"' refused, its spec field '", field.as_bytes(), b"' is not valid"].concat();
    let line = CString::from_vec_unchecked(line);
    (bus().host.say)(line.as_ptr());
    None
}

// ---- writing ----

/// `IRenderable` of a `game_object`, `ScriptAttachment` or `particles_object`, null for anything else
unsafe fn object(Any { l, at }: Any) -> Object {
    unsafe fn is<T: Known>(l: *mut State, at: c_int) -> Option<*mut T> {
        (Pointer::<T>::fits(l, at) >= 0).then(|| Pointer::<T>::get(l, at).0).filter(|it| !it.is_null())
    }
    if (lua().kind)(l, at) != USERDATA {
        return null();
    }
    if let Some(it) = is::<GameObject>(l, at) {
        return objects::object(it).map_or(null(), |it| objects::drawn(it).cast());
    }
    if let Some(it) = is::<Attachment>(l, at) {
        return it.cast(); // Its first base is what is drawn.
    }
    is::<Particles>(l, at).map_or(null(), |it| (*it).face().cast())
}

unsafe fn refuse(token: u32, why: &'static CStr) -> bool {
    xr_rs_sb_refuse_write(bus(), token, why.as_ptr())
}

/// Reads rows `{x, y, z, w}` from an array, where a number that is missing is 0. What `take` does not take is `None` in the end.
///
/// Reading can end in an error of Lua, which jumps out of here, so the rows are on the stack.
unsafe fn read_rows(Any { l, at }: Any, to: &mut [MaybeUninit<Raw>; ROWS], take: impl Fn(f64) -> Option<u32>) -> Option<(usize, bool)> {
    let lua = lua();
    if (lua.kind)(l, at) != TABLE {
        return None;
    }
    let mut good = true;
    for row in 0.. {
        (lua.pushnumber)(l, (row + 1) as f64);
        (lua.gettable)(l, at);
        match (lua.kind)(l, -1) {
            NIL => return (row != 0).then_some((row, good)),
            TABLE if row < ROWS => {}
            _ => return None,
        }
        let mut value = [0; 4];
        for (i, v) in value.iter_mut().enumerate() {
            (lua.pushnumber)(l, (i + 1) as f64);
            (lua.gettable)(l, -2);
            let number = match (lua.kind)(l, -1) {
                NUMBER => (lua.tonumber)(l, -1),
                NIL => 0.0,
                _ => return None,
            };
            let taken = take(number);
            good &= taken.is_some();
            *v = taken.unwrap_or(0);
            lua.pop(l, 1);
        }
        lua.pop(l, 1);
        to[row].write(value);
    }
    None
}

unsafe fn set_rows(token: u32, first: f64, rows: Any, kind: u8) -> bool {
    let mut room = [const { MaybeUninit::uninit() }; ROWS];
    let read = whole(first).and_then(|first| {
        let read = if kind == UINTS { read_rows(rows, &mut room, whole) } else { read_rows(rows, &mut room, |x| Some((x as f32).to_bits())) };
        Some((first, read?))
    });
    match read {
        Some((first, (count, true))) => xr_rs_sb_set_rows(bus(), token, first, room.as_ptr().cast(), count as u32, kind),
        Some(_) => refuse(token, NO_UINT),
        None => refuse(token, NO_ROWS),
    }
}

unsafe fn set_uint(token: u32, value: [f64; 4]) -> bool {
    match value.map(whole) {
        [Some(x), Some(y), Some(z), Some(w)] => xr_rs_sb_set_uint(bus(), token, &[x, y, z, w]),
        _ => refuse(token, NO_UINT),
    }
}

// ---- reading ----

unsafe fn on_lane<R>(id: Text, ask: impl FnOnce(&Lane) -> Option<R>) -> Option<R> {
    let id = text(id.0);
    bus().with(|bus| ask(bus.lane(id)?))
}

unsafe fn landed(id: Text, at: Option<u32>) -> Option<(Raw, u32)> {
    on_lane(id, |lane| lane.landed(at? as usize))
}

/// Who of those that share a lane gave a value
unsafe fn writers(id: Text, object: Object) -> Table {
    let id = text(id.0);
    bus().with(|bus| {
        let mut rows = Table::default();
        let Some(at) = bus.find(id) else { return rows };
        while let Some((owner, value)) = bus.given(at as u16, object, rows.0.len()) {
            let (owner, [x, y, z, w]) = (CString::from(owner), floats(raw(&value)));
            let mut row = Table::default();
            row.set(c"owner", bus.lanes.words.keep(&owner));
            row.set(c"x", x);
            row.set(c"y", y);
            row.set(c"z", z);
            row.set(c"w", w);
            rows.add(row);
        }
        rows
    })
}

/// All values by the names of the lanes
unsafe fn values() -> Table {
    bus().with(|bus| {
        let lanes = (0..bus.count()).map(|at| unsafe { &*bus.at(at) });
        Table(lanes.map(|lane| (lane.id.as_ptr(), Table::list(numbers(lane.bound, lane.kind)).into())).collect())
    })
}

/// A text, or an empty one instead of none
fn or_empty(word: Word) -> Cell {
    if word.is_empty() {
        c"".into()
    } else {
        word.into()
    }
}

unsafe fn list(declared_too: bool) -> Table {
    let shared = bus();
    let mut rows = shared.with(|bus| {
        let mut rows = Table::default();
        for at in 0..bus.count() {
            // SAFETY: a lane of the list, and none is freed or moved
            let lane = unsafe { &*bus.at(at) };
            if lane.registered || declared_too {
                rows.add(list_lane(bus, lane));
            }
        }
        rows
    });
    for command in LEGACY {
        let mut value: ConsoleValue = zeroed();
        if (shared.host.console)(command.as_ptr(), &mut value) != 2 || value.kind != ConsoleValue::FLOATS || value.count != 4 {
            continue;
        }
        let writer = shared.with(|bus| {
            let writer = bus.old_writer(command).unwrap_or_default().to_bytes();
            let writer = CString::new(&writer[..writer.len().min(255)]).unwrap_or_default();
            bus.lanes.words.keep(&writer)
        });
        let mut row = Table::default();
        row.set(c"id", command);
        row.set(c"owner", c"engine legacy");
        row.set(c"description", c"");
        row.set(c"state", c"legacy");
        row.set(c"writer", writer);
        row.set(c"source", c"");
        rows.add(row);
    }
    rows
}

fn list_lane(bus: &mut Bus, lane: &'static Lane) -> Table {
    let mut row = Table::default();
    let of_owner = |word: Word| if lane.registered { word.into() } else { Cell::from(c"") };
    // SAFETY: null or made by `readback_request`, and never freed while the bus is there.
    let readback = unsafe { lane.readback.as_ref() };
    row.set(c"id", lane.id);
    row.set(c"owner", of_owner(lane.owner));
    row.set(c"description", of_owner(lane.description));
    row.set(c"state", if lane.registered { c"registered" } else { c"declared" });
    row.set(c"source", of_owner(lane.source));
    row.set(c"forced", lane.is_forced);
    row.set(c"rows", lane.rows_bound.len() as u32);
    row.set(c"declared_rows", lane.rows_declared);
    row.set(c"kind", if lane.kind == UINTS { c"uint" } else { c"float" });
    row.set(c"objects", lane.objects);
    row.set(c"shared", lane.shared);
    row.set(c"writers", bus.writer_count(lane));
    row.set(c"texture", or_empty(lane.texture_bound));
    row.set(c"readback", READBACK_STATES[readback.map_or(0, |r| r.state as usize)]);
    row.set(c"readback_inflight", readback.map_or(0, |r| r.in_flight as u32));
    row.set(c"buffer_rows", lane.buffer_bound);
    row.set(c"late", lane.late);
    row.set(c"refusals", lane.refusals);
    row.set(c"refusal", Cell::Text(if lane.refusal.is_null() { c"".as_ptr() } else { lane.refusal }));
    let role = match lane.role {
        Role::None => c"",
        Role::Target => c"target",
        Role::History => c"history",
        Role::Pass => c"pass",
        Role::Mask => c"mask",
    };
    row.set(c"role", role);
    match lane.role {
        Role::None => {}
        Role::Target | Role::History => list_target(bus, &mut row, lane),
        Role::Pass => list_pass(bus, &mut row, lane),
        Role::Mask => {
            if let Some(bit) = bus.masks.bit(lane.token()) {
                row.set(c"mask_bit", bit as u32);
            }
        }
    }
    // More than one, or another than the lane has, shows that a shader and a script do not agree.
    let kinds = [c"float", c"uint"].into_iter().enumerate().filter(|(kind, _)| lane.declared_kinds & 1 << kind != 0);
    row.set(c"declared_kinds", Table::list(kinds.map(|(_, name)| name)));
    row
}

/// The one of the last frame shows the target that it belongs to.
fn list_target(bus: &mut Bus, row: &mut Table, lane: &Lane) {
    let id = lane.id.text().to_bytes();
    let is_history = lane.role == Role::History;
    let id = CString::new(if is_history { &id[..id.len() - c"_prev".count_bytes()] } else { id }).unwrap_or_default();
    let words = &mut bus.lanes.words;
    let Some(target) = bus.specs.target(&id).and_then(|at| bus.specs.target_at(at, words)) else { return };
    let status = bus.specs.status_of(&id, words);
    let released = target.released || is_history && !target.history;
    let live = status.filter(|_| !released);
    row.set(c"width", live.map_or(0, |s| s.width));
    row.set(c"height", live.map_or(0, |s| s.height));
    row.set(c"format", FORMATS.get(target.format as usize).copied().unwrap_or_default());
    row.set(c"bytes", live.map_or(0, |s| s.bytes));
    row.set(c"history", target.history);
    row.set(c"mips", target.mips);
    row.set(c"target_state", if released { c"released" } else { state(&status) });
}

fn state(status: &Option<StatusOf>) -> &'static CStr {
    status.map_or(c"pending", |s| STATES[s.state as usize])
}

/// Is there a text that is not empty?
fn has(name: *const c_char) -> bool {
    !unsafe { text(name) }.is_empty()
}

fn list_pass(bus: &mut Bus, row: &mut Table, lane: &Lane) {
    let (id, words) = (lane.id.text(), &mut bus.lanes.words);
    let Some(at) = bus.specs.pass(id) else { return };
    let Some(spec) = bus.specs.pass_at(at, words) else { return };
    let inputs = bus.specs.inputs_at(at, words);
    let status = bus.specs.status_of(id, words);
    let pass = &spec.look;
    row.set(c"stage", STAGES[pass.stage as usize]);
    row.set(c"order", f64::from(spec.order));
    let now = if spec.released {
        c"released"
    } else if !spec.enabled {
        c"off"
    } else {
        state(&status)
    };
    row.set(c"pass_state", now);
    row.set(c"reason", Cell::Text(status.map(|s| s.reason).filter(|&r| has(r)).unwrap_or(c"".as_ptr())));
    row.set(c"fails", status.map_or(0, |s| s.fails));
    row.set(c"blend", BLENDS[pass.blend as usize]);
    row.set(c"svp", spec.svp);
    if pass.runs > 1 {
        row.set(c"runs", pass.runs);
    }
    if has(pass.pingpong) {
        row.set(c"pingpong", Cell::Text(pass.pingpong));
    }
    if pass.rect != [0.0, 0.0, 1.0, 1.0] {
        row.set(c"rect", Table::list(pass.rect.map(f64::from)));
    }
    let computes = has(pass.cs);
    if computes {
        row.set(c"cs", Cell::Text(pass.cs));
    } else {
        row.set(c"ps", Cell::Text(pass.ps));
    }
    row.set(c"outputs", Table::list(pass.outputs[..pass.output_count as usize].iter().map(|&o| Cell::Text(o))));
    row.set(c"inputs", Table(inputs.into_iter().map(|[name, texture]| (name, Cell::Text(texture))).collect()));
    if computes {
        row.set(c"group", Table::list(pass.group));
    }
    if pass.has_grid {
        if pass.grid_size == FIXED {
            row.set(c"grid", Table::list(pass.grid));
        } else {
            row.set(c"grid", SIZES[pass.grid_size as usize]);
        }
    }
    if has(pass.indirect) {
        row.set(c"indirect", Table::list([Cell::Text(pass.indirect), spec.indirect_row.into()]));
    }
}

// ---- targets and passes ----

/// The table that says what a target or a pass is. Reading can end in an error of Lua, so nothing here has to be cleaned up. A text is
/// read while it is on the stack, and stays there until the function is over.
struct Spec {
    l: *mut State,
    at: c_int,
}

/// A number on the stack for a while
unsafe fn number_at(l: *mut State, table: c_int, at: u32) -> Result<Option<f64>, ()> {
    let lua = lua();
    let table = if table < 0 { table - 1 } else { table };
    (lua.pushnumber)(l, f64::from(at));
    (lua.gettable)(l, table);
    let number = match (lua.kind)(l, -1) {
        NUMBER => Ok(Some((lua.tonumber)(l, -1))),
        NIL => Ok(None),
        _ => Err(()),
    };
    lua.pop(l, 1);
    number
}

/// A whole number from 1 to `most`
unsafe fn side_at(l: *mut State, table: c_int, at: u32, most: u32) -> Result<u32, ()> {
    number_at(l, table, at)?.and_then(whole).filter(|side| (1..=most).contains(side)).ok_or(())
}

/// The numbers of a list of four, with nothing behind them
unsafe fn four(l: *mut State) -> Result<[Option<f64>; 4], ()> {
    let mut all = [None; 4];
    for (at, number) in (1..).zip(&mut all) {
        *number = number_at(l, -1, at)?;
    }
    match number_at(l, -1, 5)? {
        None => Ok(all),
        Some(_) => Err(()),
    }
}

impl Spec {
    /// Puts a field on the stack, and says what it is.
    unsafe fn push(&self, name: &str) -> c_int {
        lua().push(self.l, name.as_bytes());
        (lua().gettable)(self.l, self.at);
        (lua().kind)(self.l, -1)
    }

    unsafe fn pop(&self) {
        lua().pop(self.l, 1);
    }

    unsafe fn top(&self) -> *const c_char {
        (lua().tolstring)(self.l, -1, null_mut())
    }

    /// Which of the names the text at the top is, None if there is nothing
    unsafe fn which(&self, names: &[&CStr]) -> Result<Option<u32>, ()> {
        match (lua().kind)(self.l, -1) {
            NIL => Ok(None),
            STRING => {
                let name = CStr::from_ptr(self.top());
                names.iter().position(|&n| n == name).map(|at| Some(at as u32)).ok_or(())
            }
            _ => Err(()),
        }
    }

    unsafe fn name(&self, field: &'static str, names: &[&CStr]) -> Result<Option<u32>, &'static str> {
        self.push(field);
        let which = self.which(names).map_err(|()| field);
        self.pop();
        which
    }

    unsafe fn flag(&self, field: &'static str) -> Result<bool, &'static str> {
        let on = match self.push(field) {
            BOOLEAN => (lua().toboolean)(self.l, -1) != 0,
            NIL => false,
            _ => return Err(field),
        };
        self.pop();
        Ok(on)
    }

    /// Null if there is none
    unsafe fn text(&self, field: &'static str) -> Result<*const c_char, &'static str> {
        match self.push(field) {
            STRING => Ok(self.top()),
            NIL => {
                self.pop();
                Ok(null())
            }
            _ => Err(field),
        }
    }

    /// The name of a size or two sides
    unsafe fn size(&self, field: &'static str) -> Result<Option<(u32, [u32; 2])>, &'static str> {
        let l = self.l;
        let read = || {
            if (lua().kind)(l, -1) == TABLE {
                let w = side_at(l, -1, 1, 4096)?;
                Ok(Some((FIXED, [w, side_at(l, -1, 2, 4096)?])))
            } else {
                Ok(self.which(&SIZES)?.map(|size| (size, [0; 2])))
            }
        };
        self.push(field);
        let size = read().map_err(|()| field);
        self.pop();
        size
    }

    /// What is wrong, by the name of the field
    unsafe fn target(&self, to: &mut TargetSpec) -> Result<(), &'static str> {
        let l = self.l;
        if (lua().kind)(l, self.at) != TABLE {
            return Err("spec");
        }
        (to.size, to.sides) = self.size("size")?.unwrap_or_default();
        to.format = self.name("format", &FORMATS)?.unwrap_or(0);
        to.history = self.flag("history")?;
        to.mips = self.flag("mips")?;
        to.clear = match self.push("clear") {
            NUMBER => [(lua().tonumber)(l, -1) as f32; 4],
            TABLE => four(l).map_err(|()| "clear")?.map(|c| c.unwrap_or(0.0) as f32),
            NIL => [0.0; 4],
            _ => return Err("clear"),
        };
        self.pop();
        Ok(())
    }

    /// The same for a pass. The table with its inputs is left at `inputs` of the stack, 0 if there is none.
    unsafe fn pass(&self, to: &mut PassSpec, inputs: &mut c_int) -> Result<(), &'static str> {
        let (l, lua, pass) = (self.l, lua(), &mut to.look);
        if (lua.kind)(l, self.at) != TABLE {
            return Err("spec");
        }
        pass.stage = self.name("stage", &STAGES)?.ok_or("stage")?;
        to.order = match self.push("order") {
            NUMBER => {
                let order = (lua.tonumber)(l, -1);
                if !(-2_147_483_648.0..=2_147_483_647.0).contains(&order) || order != order.floor() {
                    return Err("order");
                }
                order as i32
            }
            NIL => 0,
            _ => return Err("order"),
        };
        self.pop();
        let (ps, cs) = (self.text("ps"), self.text("cs"));
        (pass.ps, pass.cs) = (ps?, cs?);

        if self.push("outputs") != TABLE {
            return Err("outputs");
        }
        let outputs = (lua.gettop)(l);
        loop {
            (lua.pushnumber)(l, f64::from(pass.output_count + 1));
            (lua.gettable)(l, outputs);
            match (lua.kind)(l, -1) {
                NIL => break,
                STRING if (pass.output_count as usize) < pass.outputs.len() => {}
                _ => return Err("outputs"),
            }
            pass.outputs[pass.output_count as usize] = self.top();
            pass.output_count += 1;
        }
        self.pop();
        (lua.remove)(l, outputs);

        match self.push("inputs") {
            TABLE => {
                *inputs = (lua.gettop)(l);
                (lua.pushnil)(l);
                while (lua.next)(l, *inputs) != 0 {
                    if (lua.kind)(l, -2) != STRING || (lua.kind)(l, -1) != STRING {
                        return Err("inputs");
                    }
                    self.pop();
                }
            }
            NIL => self.pop(),
            _ => return Err("inputs"),
        }

        pass.blend = self.name("blend", &BLENDS)?.unwrap_or(0);
        pass.rect = match self.push("rect") {
            TABLE => match four(l).map_err(|()| "rect")? {
                [Some(x), Some(y), Some(z), Some(w)] => [x, y, z, w].map(|v| v as f32),
                _ => return Err("rect"),
            },
            NIL => [0.0, 0.0, 1.0, 1.0],
            _ => return Err("rect"),
        };
        self.pop();
        if has(pass.cs) {
            if self.push("group") != TABLE {
                return Err("group");
            }
            for (at, side) in (1..).zip(&mut pass.group) {
                *side = side_at(l, -1, at, 1024).map_err(|()| "group")?;
            }
            self.pop();
        }
        if let Some((size, sides)) = self.size("grid")? {
            (pass.has_grid, pass.grid_size, pass.grid) = (true, size, sides);
        }

        match self.push("indirect") {
            TABLE => {
                let table = (lua.gettop)(l);
                (lua.pushnumber)(l, 1.0);
                (lua.gettable)(l, table);
                let row = number_at(l, table, 2);
                match row {
                    Ok(Some(row)) if (lua.kind)(l, -1) == STRING => to.indirect_row = whole(row).ok_or("indirect")?,
                    _ => return Err("indirect"),
                }
                pass.indirect = self.top();
                if !has(pass.indirect) {
                    return Err("indirect");
                }
                (lua.remove)(l, table);
            }
            NIL => self.pop(),
            _ => return Err("indirect"),
        }
        to.svp = self.flag("svp")?;
        pass.runs = match self.push("runs") {
            NUMBER => whole((lua.tonumber)(l, -1)).filter(|runs| (1..=16).contains(runs)).ok_or("runs")?,
            NIL => 1,
            _ => return Err("runs"),
        };
        self.pop();
        pass.pingpong = self.text("pingpong")?;
        Ok(())
    }
}

unsafe fn register_target(by: [Text; 3], Any { l, at }: Any) -> Option<f64> {
    let mut target: TargetSpec = zeroed();
    if let Err(field) = (Spec { l, at }).target(&mut target) {
        return refuse_spec("target", by[0], field);
    }
    (target.id, target.owner) = (by[0].0, by[1].0);
    let screen = (*engine_device::data()).size;
    let source = Source::of(l);
    token(xr_rs_sb_register_target(bus(), &source.texts(by), &target, screen[0], screen[1]))
}

unsafe fn register_pass(by: [Text; 3], Any { l, at }: Any) -> Option<f64> {
    let mut pass: PassSpec = zeroed();
    let mut inputs_at = 0;
    if let Err(field) = (Spec { l, at }).pass(&mut pass, &mut inputs_at) {
        return refuse_spec("pass", by[0], field);
    }
    let source = Source::of(l);
    let lua = lua();
    let mut inputs: Vec<[*const c_char; 2]> = Vec::new();
    if inputs_at != 0 {
        (lua.pushnil)(l);
        while (lua.next)(l, inputs_at) != 0 {
            if (lua.kind)(l, -2) == STRING {
                inputs.push([-2, -1].map(|at| (lua.tolstring)(l, at, null_mut())));
            }
            lua.pop(l, 1);
        }
    }
    let look: &mut Pass = &mut pass.look;
    look.inputs = inputs.len() as u32;
    look.empty_input = inputs.iter().flatten().any(|&name| !has(name));
    pass.inputs = inputs.as_ptr();
    (pass.id, pass.owner) = (by[0].0, by[1].0);
    token(xr_rs_sb_register_pass(bus(), &source.texts(by), &mut pass))
}

/// # Safety
/// `l` is the state of the scripts.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_offer_shader_bus(l: *mut State) {
    offer_in(
        l,
        c"shader_bus",
        &[
            (c"register", free(|id: Text, owner: Text, about: Text| With(move |l| register(l, [id, owner, about], MUST)))),
            (c"try_register", free(|id: Text, owner: Text, about: Text| With(move |l| register(l, [id, owner, about], TRY)))),
            (c"register_shared", free(|id: Text, owner: Text, about: Text| With(move |l| register(l, [id, owner, about], SHARE)))),
            (c"set", free(|token: u32, x: f32, y: f32, z: f32, w: f32| xr_rs_sb_set(bus(), token, &[x, y, z, w]))),
            (c"set_array", free(|token: u32, first: f64, rows: Any| set_rows(token, first, rows, 0))),
            (c"set_uint", free(|token: u32, x: f64, y: f64, z: f64, w: f64| set_uint(token, [x, y, z, w]))),
            (c"set_array_uint", free(|token: u32, first: f64, rows: Any| set_rows(token, first, rows, UINTS))),
            (c"get_uint", free(|id: Text| found(on_lane(id, |lane| lane.row(0).map(uints))))),
            (c"get", free(|id: Text| found(on_lane(id, |lane| lane.row(0).map(floats))))),
            (
                c"get_row",
                free(|id: Text, row: f64| found(on_lane(id, |lane| Some(numbers(lane.row(whole(row)?)?, lane.kind))))),
            ),
            (
                c"set_object",
                free(|token: u32, of: Any, x: f32, y: f32, z: f32, w: f32| xr_rs_sb_set_object(bus(), token, object(of), &[x, y, z, w])),
            ),
            (c"clear_object", free(|token: u32, of: Any| xr_rs_sb_set_object(bus(), token, object(of), null()))),
            (c"get_object", free(|id: Text, of: Any| of_object(id, of))),
            // These are older than those above, which take attachments too.
            (
                c"set_attachment",
                free(|token: u32, of: Any, x: f32, y: f32, z: f32, w: f32| xr_rs_sb_set_object(bus(), token, object(of), &[x, y, z, w])),
            ),
            (c"clear_attachment", free(|token: u32, of: Any| xr_rs_sb_set_object(bus(), token, object(of), null()))),
            (c"get_attachment", free(|id: Text, of: Any| of_object(id, of))),
            (c"writers", free(|id: Text| writers(id, null_mut()))),
            (
                c"writers",
                free(|id: Text, of: Any| {
                    let object = object(of);
                    if object.is_null() {
                        Table::default()
                    } else {
                        writers(id, object)
                    }
                }),
            ),
            (c"set_texture", free(|token: u32, name: Text| xr_rs_sb_set_texture(bus(), token, name.0))),
            (
                c"get_texture",
                free(|id: Text| on_lane(id, |lane| Some(lane.texture_bound).filter(|t| !t.is_empty())).map(|t| Text(t.as_ptr()))),
            ),
            (
                c"set_readback",
                free(|token: u32, source: Text, x: f32, y: f32, w: f64, h: f64, reduce: Text| match (whole(w), whole(h)) {
                    (Some(w), Some(h)) => xr_rs_sb_set_readback(bus(), token, source.0, x, y, w, h, reduce.0),
                    _ => refuse(token, NO_BLOCK),
                }),
            ),
            (
                c"set_readback_rows",
                free(|token: u32, source: Text, first: f64, count: f64, reduce: Text| match (whole(first), whole(count)) {
                    (Some(first), Some(count)) => xr_rs_sb_set_readback_rows(bus(), token, source.0, first, count, reduce.0),
                    _ => refuse(token, NO_ROW),
                }),
            ),
            (c"get_readback", free(|id: Text| found(landed(id, Some(0)).map(|(v, frame)| and(floats(v), frame))))),
            (c"get_readback", free(|id: Text, at: f64| found(landed(id, whole(at)).map(|(v, frame)| and(floats(v), frame))))),
            (c"get_readback_uint", free(|id: Text| found(landed(id, Some(0)).map(|(v, frame)| and(uints(v), frame))))),
            (c"get_readback_uint", free(|id: Text, at: f64| found(landed(id, whole(at)).map(|(v, frame)| and(uints(v), frame))))),
            (
                c"set_buffer",
                free(|token: u32, rows: f64| match whole(rows) {
                    Some(rows) => xr_rs_sb_set_buffer(bus(), token, rows),
                    None => refuse(token, NO_BUFFER),
                }),
            ),
            (c"set_late", free(|token: u32, on: bool| xr_rs_sb_set_late(bus(), token, on))),
            (c"has", free(|id: Text| on_lane(id, |_| Some(())).is_some())),
            (c"describe", free(|id: Text| of_registered(id, |lane| lane.description))),
            (c"owner_of", free(|id: Text| of_registered(id, |lane| lane.owner))),
            (c"last_refusal", free(|id: Text| Text(xr_rs_sb_last_refusal(bus(), id.0)))),
            (
                c"stats",
                free(|id: Text| {
                    found(on_lane(id, |lane| Some([lane.changes, lane.last_change_frame, lane.bound_frame, lane.writes].map(f64::from))))
                }),
            ),
            (c"get_pending", free(|id: Text| {
                let id = text(id.0);
                found(bus().with(|bus| Some(numbers(bus.pending(id)?, bus.lane(id)?.kind))))
            })),
            (c"list", free(|| list(false))),
            (c"list", free(|declared_too: bool| list(declared_too))),
            (c"values", free(|| values())),
            (c"register_target", free(|id: Text, owner: Text, about: Text, spec: Any| register_target([id, owner, about], spec))),
            (c"register_pass", free(|id: Text, owner: Text, about: Text, spec: Any| register_pass([id, owner, about], spec))),
            (c"enable_pass", free(|token: u32, on: bool| xr_rs_sb_enable_pass(bus(), token, on))),
            (c"release_pass", free(|token: u32| xr_rs_sb_release_pass(bus(), token))),
            (c"release_target", free(|token: u32| xr_rs_sb_release_target(bus(), token))),
            (
                c"get_pass_time",
                free(|id: Text| {
                    let id = text(id.0);
                    found(bus().with(|bus| bus.pass_time(id)).map(|(time, frames)| and(time.map(f64::from), frames)))
                }),
            ),
            (
                c"register_mask",
                free(|id: Text, owner: Text, about: Text| {
                    With(move |l| token(xr_rs_sb_register_mask(bus(), &Source::of(l).texts([id, owner, about]))))
                }),
            ),
            (c"set_mask", free(|token: u32, of: Any, on: bool| xr_rs_sb_set_mask(bus(), token, object(of), on))),
            (
                c"get_mask",
                free(|of: Any| {
                    let object = object(of);
                    let shared = bus();
                    f64::from(if object.is_null() { 0 } else { *shared.host.mask(object) & shared.with(|bus| bus.masks.live) })
                }),
            ),
            (c"release_mask", free(|token: u32| xr_rs_sb_release_mask(bus(), token))),
            (c"set_mask_layer", free(|token: u32, on: bool| xr_rs_sb_mask_way(bus(), token, LAYER, on))),
            (c"set_mask_hidden", free(|token: u32, on: bool| xr_rs_sb_mask_way(bus(), token, HIDDEN, on))),
            (c"set_mask_forward", free(|token: u32, on: bool| xr_rs_sb_mask_way(bus(), token, FORWARD, on))),
            (c"gpu_lanes", free(|| bus().with(|bus| bus.lanes.gpu_lanes))),
            (c"pass_slots", free(|| f64::from(bus().with(|bus| bus.lanes.pass_slots)))),
            (c"targets", free(|| bus().with(|bus| bus.lanes.targets_on))),
            (c"masks", free(|| bus().with(|bus| bus.lanes.mask && !bus.lanes.mask_msaa))),
            (c"version", free(|| VERSION)),
        ],
    );
}

/// `XrRsBusWay`
const LAYER: u32 = 0;
const HIDDEN: u32 = 1;
const FORWARD: u32 = 2;

unsafe fn of_object(id: Text, of: Any) -> Found<4> {
    let (id, object, shared) = (text(id.0), object(of), bus());
    found(shared.with(|bus| bus.of(&shared.host, id, object)).map(floats))
}

unsafe fn of_registered(id: Text, ask: impl FnOnce(&Lane) -> Word) -> Option<Text> {
    on_lane(id, |lane| lane.registered.then(|| Text(ask(lane).as_ptr())))
}
