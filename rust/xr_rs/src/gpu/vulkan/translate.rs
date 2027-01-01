//! Turns the machine code of Direct3D's shaders into SPIR-V, instruction by instruction. The compilers of the graphics drivers do the rest:
//! what Microsoft's compiler gives is optimized already.
//!
//! - A register is a variable of four whole numbers; instructions read it as what they want.
//! - Values go from one shader to the next by the number of their register, as in Direct3D 11, whatever they are called. What the shader
//!   before does not put out is zero.
//! - Pictures and samplers are in rows that all shaders share (set 0). Which ones a shader has it reads in the push constants: [`Word`].
//!   Numbers ("constant buffers") have places of their own (set 1).

use super::dxbc::{kind, op, Instruction, Operand, Shader, Stage};
use super::spirv::{class, deco, glsl, o, Id, Module, Num};
use std::collections::{BTreeMap, HashMap};
use Num::{F, S, U};

/// The bindings of set 0
pub mod row {
    pub const IMAGES: u32 = 0;
    pub const SAMPLERS: u32 = 1;
    pub const TEXELS: u32 = 2;
    pub const WRITTEN_IMAGES: u32 = 3;
    pub const WRITTEN_TEXELS: u32 = 4;
}
/// For each [`Stage`]: the first place of its numbers in set 1, and how many it has. Together as many as every graphics card has
pub const NUMBERS: [(u32, u32); 6] = [(0, 14), (14, 10), (24, 3), (27, 2), (29, 3), (0, 14)];
/// For each [`Stage`]: its first word in the push constants, and how many it has
pub const WORDS: [(u32, u32); 6] = [(0, 40), (40, 16), (56, 4), (60, 2), (62, 2), (0, 64)];

/// What the words of a shader in the push constants say, one after the other
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Word {
    /// The place in the row of images (or texels, for dimension 1) of what is bound here, and the dimension: `D3D10_SB_RESOURCE_DIMENSION`
    Seen { place: u8, dimension: u8 },
    /// The places of two samplers, 16 bits each
    Samplers(u8, Option<u8>),
    /// Three words: the address of a buffer, and its size in bytes
    Rows(u8),
    /// What compute shaders write to
    Written { place: u8, is_buffer: bool },
    WrittenRows(u8),
}
impl Word {
    fn count(self) -> u32 {
        if matches!(self, Word::Rows(_) | Word::WrittenRows(_)) { 3 } else { 1 }
    }
}
/// What has to be known of the others that it works with
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct With {
    /// Pixel shaders: which registers the shader before puts out, a bit each
    pub given: u32,
    /// Vertex shaders: of each register whether what the vertex has there are whole numbers (1), or with a sign (2). Two bits each
    pub whole: u64,
    /// The graphics card can keep to the rules for infinity and the like.
    pub strict: bool,
}
pub struct Translated {
    pub code: Vec<u32>,
    pub words: Vec<Word>,
    /// Which numbers it reads, a bit each
    pub numbers: u32,
    /// Registers that it puts out, or targets of a pixel shader, a bit each
    pub puts_out: u32,
}

/// Registers that it puts out for the next one, or the targets that a pixel shader writes, a bit each. Its description may name more.
pub fn puts_out(shader: &Shader) -> u32 {
    let all = shader.code.iter().filter(|i| i.op == op::DCL_OUTPUT).filter_map(|i| i.operands.first()).filter(|o| o.kind == kind::OUTPUT);
    all.fold(0, |all, o| all | 1 << (o.register() & 31))
}

/// How a picture of a dimension is described: `Dim`, whether it is an array, has samples, numbers for a place, and of these for a distance
fn form(dimension: u32) -> Option<(u32, u32, u32, usize, usize)> {
    Some(match dimension {
        1 => (5, 0, 0, 1, 0),
        2 => (0, 0, 0, 1, 1),
        3 => (1, 0, 0, 2, 2),
        4 => (1, 0, 1, 2, 2),
        5 => (2, 0, 0, 3, 3),
        6 => (3, 0, 0, 3, 0),
        7 => (0, 1, 0, 2, 1),
        8 => (1, 1, 0, 3, 2),
        9 => (1, 1, 1, 3, 2),
        10 => (3, 1, 0, 4, 0),
        _ => return None,
    })
}
mod cap {
    pub const SHADER: u32 = 1;
    pub const GEOMETRY: u32 = 2;
    pub const GATHER_EXTENDED: u32 = 25;
    pub const IMAGES_INDEXED: u32 = 29;
    pub const WRITTEN_INDEXED: u32 = 31;
    pub const CLIP: u32 = 32;
    pub const SAMPLE_RATE: u32 = 35;
    pub const SAMPLED_1D: u32 = 43;
    pub const IMAGE_1D: u32 = 44;
    pub const CUBE_ARRAY: u32 = 45;
    pub const TEXELS: u32 = 46;
    pub const WRITTEN_TEXELS: u32 = 47;
    pub const QUERY: u32 = 50;
    pub const DERIVATIVES: u32 = 51;
    pub const READ_ANY: u32 = 55;
    pub const WRITE_ANY: u32 = 56;
    pub const STRICT: u32 = 4466;
    pub const DRAW: u32 = 4427;
    pub const ROWS: u32 = 5302;
    pub const TEXELS_INDEXED: u32 = 5304;
    pub const WRITTEN_TEXELS_INDEXED: u32 = 5305;
    pub const PHYSICAL: u32 = 5347;
    pub const DEMOTE: u32 = 5379;
}
mod built_in {
    pub const POSITION: u32 = 0;
    pub const CLIP: u32 = 3;
    pub const PRIMITIVE: u32 = 7;
    pub const LAYER: u32 = 9;
    pub const VIEWPORT: u32 = 10;
    pub const FRAG_COORD: u32 = 15;
    pub const FRONT: u32 = 17;
    pub const SAMPLE: u32 = 18;
    pub const SAMPLE_MASK: u32 = 20;
    pub const DEPTH: u32 = 22;
    pub const GROUP: u32 = 26;
    pub const IN_GROUP: u32 = 27;
    pub const THREAD: u32 = 28;
    pub const FLAT: u32 = 29;
    pub const VERTEX: u32 = 42;
    pub const INSTANCE: u32 = 43;
    pub const BASE_VERTEX: u32 = 4424;
    pub const BASE_INSTANCE: u32 = 4425;
}
/// `D3D_NAME` and `D3D10_SB_NAME`, which agree in these
mod system {
    pub const POSITION: u32 = 1;
    pub const CLIP: u32 = 2;
    pub const LAYER: u32 = 4;
    pub const VIEWPORT: u32 = 5;
    pub const VERTEX: u32 = 6;
    pub const PRIMITIVE: u32 = 7;
    pub const INSTANCE: u32 = 8;
    pub const FRONT: u32 = 9;
    pub const SAMPLE: u32 = 10;
}

#[derive(Clone, Copy)]
enum Registers {
    /// A variable each
    Single(u32),
    /// One with all of them
    Array(Id),
}
#[derive(Clone, Copy)]
struct Picture {
    dimension: u32,
    num: Num,
    word: u32,
}
#[derive(Clone, Copy)]
enum Bytes {
    /// Their first word in the push constants, and the bytes of a row
    Far(u32, u32),
    /// In the memory of a group of threads
    Shared(Id, u32, u32),
}
enum Block {
    If { otherwise: Id, end: Id, had_else: bool },
    Loop { head: Id, next: Id, end: Id },
    Switch { cases: Vec<Id>, at: usize, end: Id },
}
/// Where a value goes when the shader is done
enum Out {
    Row(u32, Id, Num),
    Position(u32, Id),
    Clip(Id, Vec<(u32, u32)>),
    One(u32, u32, Id, Num),
    Depth(Id),
    Coverage(Id),
}

type Done<T = ()> = Result<T, String>;

struct Translator<'a> {
    m: Module,
    from: &'a Shader,
    with: With,
    stage: Stage,
    uint4: Id,
    private4: Id,
    registers: HashMap<(u32, u32), Id>,
    arrays: HashMap<u32, Id>,
    inputs: Registers,
    /// Of geometry shaders, by their registers
    corners: HashMap<u32, (Id, bool)>,
    table: Option<Id>,
    numbers: HashMap<u32, Id>,
    pictures: HashMap<u32, Picture>,
    written: HashMap<u32, Picture>,
    samplers: HashMap<u32, u32>,
    rows: HashMap<(u32, u32), Bytes>,
    push: Option<Id>,
    push_block: Vec<Word>,
    bound: HashMap<Vec<u32>, Id>,
    outs: Vec<Out>,
    blocks: Vec<Block>,
    special: HashMap<u32, Id>,
    /// Whether the block that is written now has no end yet
    is_open: bool,
    exact: bool,
}

/// Of a shader that Microsoft's compiler made
pub fn translate(from: &Shader, with: With) -> Done<Translated> {
    let mut m = Module::new();
    m.capability(cap::SHADER);
    let uint4 = m.num(U, 4);
    let private4 = m.pointer(class::PRIVATE, uint4);
    let t = Translator {
        m,
        from,
        with,
        stage: from.stage,
        uint4,
        private4,
        registers: HashMap::new(),
        arrays: HashMap::new(),
        inputs: Registers::Single(kind::INPUT),
        corners: HashMap::new(),
        table: None,
        numbers: HashMap::new(),
        pictures: HashMap::new(),
        written: HashMap::new(),
        samplers: HashMap::new(),
        rows: HashMap::new(),
        push: None,
        push_block: vec![],
        bound: HashMap::new(),
        outs: vec![],
        blocks: vec![],
        special: HashMap::new(),
        is_open: true,
        exact: false,
    };
    t.run()
}

impl Translator<'_> {
    fn run(mut self) -> Done<Translated> {
        let model = match self.stage {
            Stage::Vertex => 0,
            Stage::Geometry => 3,
            Stage::Pixel => 4,
            Stage::Compute => 5,
            Stage::Hull | Stage::Domain => return Err("tessellation is not translated yet".into()),
        };
        if self.with.strict {
            self.m.capability(cap::STRICT);
            self.m.mode(&[4461, 32]); // SignedZeroInfNanPreserve
        }
        self.declare()?;
        let from = self.from;
        for (i, it) in from.code.iter().enumerate() {
            self.exact = self.exact_all(it);
            self.instruction(i, it).map_err(|why| format!("instruction {i} ({}): {why}", it.op))?;
        }
        if self.is_open {
            self.finish_outputs();
            self.m.put(o::RETURN, &[]);
        }
        let numbers = self.numbers.keys().fold(0, |all, n| all | 1 << n);
        Ok(Translated { code: self.m.finish(model), words: self.push_block, numbers, puts_out: puts_out(from) })
    }
    fn exact_all(&self, it: &Instruction) -> bool {
        it.word >> 19 & 15 != 0
    }

    // ---- variables ----

    fn private(&mut self) -> Id {
        let zero = self.m.null(self.uint4);
        self.m.variable(class::PRIVATE, self.uint4, Some(zero))
    }
    fn register(&mut self, of: u32, number: u32) -> Id {
        if let Some(&id) = self.registers.get(&(of, number)) {
            return id;
        }
        let id = self.private();
        self.registers.insert((of, number), id);
        id
    }
    fn built_in(&mut self, class: u32, number: u32, ty: Id) -> Id {
        let id = self.m.variable(class, ty, None);
        self.m.decorate(id, &[deco::BUILT_IN, number]);
        // Whole numbers between shaders are never blended, and pixel shaders have to say so.
        if class == class::INPUT && self.stage == Stage::Pixel && matches!(number, built_in::SAMPLE | built_in::PRIMITIVE | built_in::LAYER) {
            self.m.decorate(id, &[deco::FLAT]);
        }
        id
    }
    fn word(&mut self, what: Word) -> Done<u32> {
        let (first, most) = WORDS[self.stage as usize];
        let at: u32 = self.push_block.iter().map(|w| w.count()).sum();
        if at + what.count() > most {
            return Err("more pictures than there is room for".into());
        }
        self.push_block.push(what);
        Ok(first + at)
    }
    fn push_word(&mut self, number: u32) -> Id {
        let uint = self.m.num(U, 1);
        let push = match self.push {
            Some(push) => push,
            None => {
                let all = self.m.array(uint, 64, 4);
                let block = self.m.block(all);
                let new = self.m.variable(class::PUSH, block, None);
                self.push = Some(new);
                new
            }
        };
        let pointer = self.m.pointer(class::PUSH, uint);
        let (zero, number) = (self.m.constant(U, 0), self.m.constant(U, number));
        let at = self.m.get(o::ACCESS_CHAIN, pointer, &[push, zero, number]);
        self.m.get(o::LOAD, uint, &[at])
    }
    /// A variable for something in set 0
    fn in_row(&mut self, binding: u32, class: u32, ty: Id) -> Id {
        let key = vec![binding, ty];
        if let Some(&id) = self.bound.get(&key) {
            return id;
        }
        self.m.capability(cap::ROWS);
        let all = self.m.endless(ty, 0);
        let id = self.m.variable(class, all, None);
        self.m.decorate(id, &[deco::SET, 0]);
        self.m.decorate(id, &[deco::BINDING, binding]);
        self.bound.insert(key, id);
        id
    }

    // ---- declarations ----

    fn declare(&mut self) -> Done {
        let from = self.from;
        let is_indexed = |of: u32, place: usize| {
            fn look(o: &Operand, of: u32, place: usize) -> bool {
                (o.kind == of && o.index.get(place).is_some_and(|i| i.and.is_some())) || o.index.iter().filter_map(|i| i.and.as_deref()).any(|o| look(o, of, place))
            }
            from.code.iter().any(|i| i.operands.iter().any(|o| look(o, of, place)))
        };
        if is_indexed(kind::OUTPUT, 0) {
            return Err("its outputs are chosen by a number".into());
        }
        if self.stage != Stage::Geometry && is_indexed(kind::INPUT, 0) {
            let all = self.m.array(self.uint4, 32, 0);
            self.inputs = Registers::Array(self.m.variable(class::PRIVATE, all, None));
        }
        let mut clips_in: Vec<(u32, u8)> = vec![];
        let mut clips_out: Vec<(u32, u8)> = vec![];
        let mut plain_in: BTreeMap<u32, u32> = BTreeMap::new(); // and how they are blended
        let mut system_in: Vec<(u32, u32, u8)> = vec![];
        let mut samplers: Vec<u8> = vec![];
        let corners = from.code.iter().find(|i| i.op == op::DCL_GS_INPUT).map_or(0, |i| match i.word >> 11 & 63 {
            1 => 1,
            2 => 2,
            3 => 3,
            6 => 4,
            7 => 6,
            _ => 0,
        });
        for it in &from.code {
            let first = it.operands.first();
            let register = first.map_or(0, |o| o.index.last().map_or(0, |i| i.at));
            let mask = first.map_or(0, |o| o.mask);
            let rest = it.rest.first().copied().unwrap_or(0);
            match it.op {
                op::DCL_FLAGS => {
                    // "refactoringAllowed" is bit 11, early depth bit 13
                    if it.word >> 13 & 1 != 0 && self.stage == Stage::Pixel {
                        self.m.mode(&[9]);
                    }
                }
                op::DCL_CONSTANTS => self.declare_numbers(first.unwrap())?,
                op::DCL_SAMPLER => samplers.push(register as u8),
                op::DCL_RESOURCE => {
                    let dimension = it.word >> 11 & 31;
                    form(dimension).ok_or("a picture of an unknown dimension")?;
                    let word = self.word(Word::Seen { place: register as u8, dimension: dimension as u8 })?;
                    self.pictures.insert(register, Picture { dimension, num: num_of(rest), word });
                }
                op::DCL_WRITTEN_TYPED => {
                    let dimension = it.word >> 11 & 31;
                    form(dimension).ok_or("a picture of an unknown dimension")?;
                    let word = self.word(Word::Written { place: register as u8, is_buffer: dimension == 1 })?;
                    self.written.insert(register, Picture { dimension, num: num_of(rest), word });
                }
                op::DCL_RESOURCE_RAW | op::DCL_RESOURCE_ROWS => {
                    let word = self.word(Word::Rows(register as u8))?;
                    self.rows.insert((kind::RESOURCE, register), Bytes::Far(word, rest));
                }
                op::DCL_WRITTEN_RAW | op::DCL_WRITTEN_ROWS => {
                    let word = self.word(Word::WrittenRows(register as u8))?;
                    self.rows.insert((kind::WRITTEN, register), Bytes::Far(word, rest));
                }
                op::DCL_SHARED_RAW | op::DCL_SHARED_ROWS => {
                    let (stride, size) = if it.op == op::DCL_SHARED_RAW { (0, rest) } else { (rest, rest * it.rest.get(1).copied().unwrap_or(1)) };
                    let uint = self.m.num(U, 1);
                    let all = self.m.array(uint, (size / 4).max(1), 0);
                    let id = self.m.variable(class::WORKGROUP, all, None);
                    self.rows.insert((kind::SHARED, register), Bytes::Shared(id, stride, size));
                }
                op::DCL_GROUP => {
                    let sides = [0, 1, 2].map(|i| it.rest.get(i).copied().unwrap_or(1));
                    self.m.mode(&[17, sides[0], sides[1], sides[2]]);
                }
                op::DCL_ARRAY => {
                    let all = self.m.array(self.uint4, it.rest.get(1).copied().unwrap_or(1).max(1), 0);
                    let id = self.m.variable(class::PRIVATE, all, None);
                    self.arrays.insert(rest, id);
                }
                op::CUSTOM if it.word >> 11 == 3 => {
                    let rows: Vec<Id> = it.rest.chunks_exact(4).map(|row| self.m.constants(U, row)).collect();
                    let all = self.m.array(self.uint4, rows.len().max(1) as u32, 0);
                    let first = self.m.composite(all, &rows);
                    self.table = Some(self.m.variable(class::PRIVATE, all, Some(first)));
                }
                op::DCL_INPUT if first.unwrap().kind == kind::INPUT => {
                    plain_in.insert(register, 0);
                }
                op::DCL_INPUT_PS => {
                    plain_in.entry(register).or_insert(it.word >> 11 & 15);
                }
                op::DCL_INPUT_SGV | op::DCL_INPUT_SIV | op::DCL_INPUT_PS_SGV | op::DCL_INPUT_PS_SIV => {
                    if rest == system::CLIP { clips_in.push((register, mask)) } else { system_in.push((register, rest, mask)) }
                }
                op::DCL_OUTPUT => self.declare_output(first.unwrap()),
                op::DCL_OUTPUT_SIV => match rest {
                    system::POSITION => {
                        let float4 = self.m.num(F, 4);
                        let id = self.built_in(class::OUTPUT, built_in::POSITION, float4);
                        // Several passes draw the same things and compare their depths.
                        self.m.decorate(id, &[deco::INVARIANT]);
                        self.outs.push(Out::Position(register, id));
                    }
                    system::CLIP => clips_out.push((register, mask)),
                    system::LAYER | system::VIEWPORT => {
                        let int = self.m.num(S, 1);
                        let id = self.built_in(class::OUTPUT, if rest == system::LAYER { built_in::LAYER } else { built_in::VIEWPORT }, int);
                        self.outs.push(Out::One(register, mask.trailing_zeros(), id, S));
                    }
                    other => return Err(format!("puts out a value of the system that is not known: {other}")),
                },
                op::DCL_GS_OUTPUT => {
                    self.m.mode(&[match it.word >> 11 & 127 {
                        1 => 27, // points
                        3 => 28, // a strip of lines
                        _ => 29, // and of triangles
                    }])
                }
                op::DCL_MOST_VERTICES => self.m.mode(&[26, rest]),
                _ => {}
            }
        }
        for pair in samplers.chunks(2) {
            let word = self.word(Word::Samplers(pair[0], pair.get(1).copied()))?;
            pair.iter().enumerate().for_each(|(i, s)| drop(self.samplers.insert((*s).into(), word * 2 + i as u32)));
        }
        if !clips_out.is_empty() {
            let float = self.m.num(F, 1);
            let parts = parts(&clips_out);
            let all = self.m.array(float, parts.len() as u32, 0);
            self.m.capability(cap::CLIP);
            let id = self.built_in(class::OUTPUT, built_in::CLIP, all);
            self.outs.push(Out::Clip(id, parts));
        }
        match self.stage {
            Stage::Geometry => {
                self.m.capability(cap::GEOMETRY);
                self.m.mode(&[0, 1]); // runs once
                self.m.mode(&[match corners {
                    1 => 19,
                    2 => 20,
                    3 => 22,
                    4 => 21,
                    6 => 23,
                    _ => return Err("a geometry shader for an unknown form".into()),
                }]);
                self.corners_in(corners, &plain_in, &system_in, &clips_in);
            }
            Stage::Pixel => {
                self.m.mode(&[7]); // the first pixel is above
                if self.outs.iter().any(|o| matches!(o, Out::Depth(_))) {
                    self.m.mode(&[12]);
                }
            }
            _ => {}
        }
        if self.stage != Stage::Geometry {
            self.load_inputs(&plain_in, &system_in, &clips_in)?;
        }
        Ok(())
    }
    fn declare_numbers(&mut self, o: &Operand) -> Done {
        let (place, size) = (o.register(), o.index.get(1).map_or(0, |i| i.at));
        let (first, most) = NUMBERS[self.stage as usize];
        if place >= most {
            return Err(format!("numbers in place {place}, and there are only {most}"));
        }
        let float4 = self.m.num(F, 4);
        let all = self.m.array(float4, if size == 0 { 4096 } else { size }, 16);
        let block = self.m.block(all);
        let id = self.m.variable(class::UNIFORM, block, None);
        self.m.decorate(id, &[deco::SET, 1]);
        self.m.decorate(id, &[deco::BINDING, first + place]);
        self.numbers.insert(place, id);
        Ok(())
    }
    fn declare_output(&mut self, o: &Operand) {
        let register = o.register();
        match o.kind {
            kind::DEPTH | kind::DEPTH_GREATER | kind::DEPTH_LESS => {
                let float = self.m.num(F, 1);
                let id = self.built_in(class::OUTPUT, built_in::DEPTH, float);
                match o.kind {
                    kind::DEPTH_GREATER => self.m.mode(&[14]),
                    kind::DEPTH_LESS => self.m.mode(&[15]),
                    _ => {}
                }
                self.outs.push(Out::Depth(id));
            }
            kind::COVERAGE => {
                let int = self.m.num(S, 1);
                let all = self.m.array(int, 1, 0);
                let id = self.built_in(class::OUTPUT, built_in::SAMPLE_MASK, all);
                self.outs.push(Out::Coverage(id));
            }
            kind::OUTPUT => {
                if self.outs.iter().any(|o| matches!(o, Out::Row(r, ..) if *r == register)) {
                    return; // another part of the same one
                }
                let num = match self.from.outputs.iter().find(|v| v.register == register).map(|v| v.kind) {
                    Some(1) if self.stage == Stage::Pixel => U,
                    Some(2) if self.stage == Stage::Pixel => S,
                    _ => F,
                };
                let ty = self.m.num(num, 4);
                let id = self.m.variable(class::OUTPUT, ty, None);
                self.m.decorate(id, &[deco::LOCATION, register]);
                self.outs.push(Out::Row(register, id, num));
            }
            _ => {}
        }
    }
    /// A variable for what comes from the vertices or the shader before
    fn plain_input(&mut self, register: u32, num: Num, corners: u32) -> Id {
        let mut ty = self.m.num(num, 4);
        if corners != 0 {
            ty = self.m.array(ty, corners, 0);
        }
        let id = self.m.variable(class::INPUT, ty, None);
        self.m.decorate(id, &[deco::LOCATION, register]);
        id
    }
    fn corners_in(&mut self, corners: u32, plain: &BTreeMap<u32, u32>, system: &[(u32, u32, u8)], clips: &[(u32, u8)]) {
        for &register in plain.keys() {
            if self.with.given >> register & 1 != 0 {
                let id = self.plain_input(register, F, corners);
                self.corners.insert(register, (id, false));
            }
        }
        let float4 = self.m.num(F, 4);
        for &(register, _, _) in system.iter().filter(|s| s.1 == system::POSITION) {
            let all = self.m.array(float4, corners, 0);
            let id = self.built_in(class::INPUT, built_in::POSITION, all);
            self.corners.insert(register, (id, false));
        }
        if !clips.is_empty() {
            // Only the first register can hold them, which is enough for eight of them in two.
            let float = self.m.num(F, 1);
            let parts = parts(clips);
            let one = self.m.array(float, parts.len() as u32, 0);
            let all = self.m.array(one, corners, 0);
            self.m.capability(cap::CLIP);
            let id = self.built_in(class::INPUT, built_in::CLIP, all);
            for (i, &(register, _)) in clips.iter().enumerate() {
                let first = parts.iter().position(|p| p.0 == register).unwrap_or(i) as u32;
                self.corners.insert(register, (id, true));
                self.special.insert(0x1000 + register, first << 4 | parts.iter().filter(|p| p.0 == register).count() as u32);
            }
        }
    }
    fn load_inputs(&mut self, plain: &BTreeMap<u32, u32>, system: &[(u32, u32, u8)], clips: &[(u32, u8)]) -> Done {
        for (&register, &blended) in plain {
            let whole = self.with.whole >> ((register & 31) * 2) & 3;
            let num = match whole {
                _ if self.stage != Stage::Vertex => F,
                1 => U,
                2 => S,
                _ => F,
            };
            if self.stage == Stage::Pixel && self.with.given >> register & 1 == 0 {
                continue; // zeros
            }
            let id = self.plain_input(register, num, 0);
            match blended {
                1 => self.m.decorate(id, &[deco::FLAT]),
                3 => self.m.decorate(id, &[deco::CENTROID]),
                4 => self.m.decorate(id, &[deco::NO_PERSPECTIVE]),
                5 => [deco::NO_PERSPECTIVE, deco::CENTROID].iter().for_each(|d| self.m.decorate(id, &[*d])),
                6 | 7 => {
                    self.m.capability(cap::SAMPLE_RATE);
                    self.m.decorate(id, &[deco::SAMPLE]);
                    if blended == 7 {
                        self.m.decorate(id, &[deco::NO_PERSPECTIVE]);
                    }
                }
                _ => {}
            }
            let ty = self.m.num(num, 4);
            let value = self.m.get(o::LOAD, ty, &[id]);
            self.write_input(register, 15, value, num);
        }
        let (uint, int, float) = (self.m.num(U, 1), self.m.num(S, 1), self.m.num(F, 1));
        for &(register, what, mask) in system {
            let (value, num) = match what {
                system::POSITION => {
                    let float4 = self.m.num(F, 4);
                    let id = self.built_in(class::INPUT, built_in::FRAG_COORD, float4);
                    let at = self.m.get(o::LOAD, float4, &[id]);
                    let (w, one) = (self.m.get(o::COMPOSITE_EXTRACT, float, &[at, 3]), self.m.constant(F, 1f32.to_bits()));
                    let w = self.m.get(o::F_DIV, float, &[one, w]);
                    (self.m.get(82, float4, &[w, at, 3]), F) // OpCompositeInsert
                }
                system::VERTEX | system::INSTANCE => {
                    self.m.capability(cap::DRAW);
                    let [all, first] = if what == system::VERTEX { [built_in::VERTEX, built_in::BASE_VERTEX] } else { [built_in::INSTANCE, built_in::BASE_INSTANCE] };
                    let [all, first] = [all, first].map(|b| {
                        let id = self.built_in(class::INPUT, b, int);
                        self.m.get(o::LOAD, int, &[id])
                    });
                    (self.m.get(o::I_SUB, int, &[all, first]), S)
                }
                system::FRONT => {
                    let bool = self.m.bool(1);
                    let id = self.built_in(class::INPUT, built_in::FRONT, bool);
                    let is = self.m.get(o::LOAD, bool, &[id]);
                    let (yes, no) = (self.m.constant(U, u32::MAX), self.m.constant(U, 0));
                    (self.m.get(o::SELECT, uint, &[is, yes, no]), U)
                }
                system::SAMPLE | system::PRIMITIVE | system::LAYER => {
                    let number = match what {
                        system::SAMPLE => {
                            self.m.capability(cap::SAMPLE_RATE);
                            built_in::SAMPLE
                        }
                        // Pixel shaders may only see these two if there can be geometry shaders.
                        system::LAYER => {
                            self.m.capability(cap::GEOMETRY);
                            built_in::LAYER
                        }
                        _ => {
                            self.m.capability(cap::GEOMETRY);
                            built_in::PRIMITIVE
                        }
                    };
                    let id = self.built_in(class::INPUT, number, int);
                    (self.m.get(o::LOAD, int, &[id]), S)
                }
                other => return Err(format!("wants a value of the system that is not known: {other}")),
            };
            self.write_input(register, if what == system::POSITION { 15 } else { mask }, value, num);
        }
        if !clips.is_empty() {
            let parts = parts(clips);
            let all = self.m.array(float, parts.len() as u32, 0);
            self.m.capability(cap::CLIP);
            let id = self.built_in(class::INPUT, built_in::CLIP, all);
            let all = self.m.get(o::LOAD, all, &[id]);
            for (i, (register, part)) in parts.into_iter().enumerate() {
                let value = self.m.get(o::COMPOSITE_EXTRACT, float, &[all, i as u32]);
                self.write_input(register, 1 << part, value, F);
            }
        }
        Ok(())
    }
    fn write_input(&mut self, register: u32, mask: u8, value: Id, num: Num) {
        let at = match self.inputs {
            Registers::Single(of) => self.register(of, register),
            Registers::Array(all) => {
                let number = self.m.constant(U, register);
                self.m.get(o::ACCESS_CHAIN, self.private4, &[all, number])
            }
        };
        // A lone number for several parts goes to the first one.
        let mask = if mask == 15 { 15 } else { 1 << mask.trailing_zeros() };
        self.store(at, mask, value, num);
    }

    // ---- reading and writing registers ----

    fn cast(&mut self, value: Id, from: Num, to: Num, count: usize) -> Id {
        if from == to {
            return value;
        }
        let ty = self.m.num(to, count);
        self.m.get(o::BITCAST, ty, &[value])
    }
    /// The parts of a row of four that are named
    fn choose(&mut self, four: Id, num: Num, parts: &[u8]) -> Id {
        let ty = self.m.num(num, parts.len());
        match parts {
            [one] => self.m.get(o::COMPOSITE_EXTRACT, ty, &[four, (*one).into()]),
            [0, 1, 2, 3] => four,
            _ => {
                let words: Vec<u32> = [four, four].into_iter().chain(parts.iter().map(|p| (*p).into())).collect();
                self.m.get(o::VECTOR_SHUFFLE, ty, &words)
            }
        }
    }
    fn store(&mut self, at: Id, mask: u8, value: Id, num: Num) {
        let count = mask.count_ones() as usize;
        let value = self.cast(value, num, U, count);
        if count == 4 {
            return self.m.put(o::STORE, &[at, value]);
        }
        if count == 1 {
            let (uint, part) = (self.m.num(U, 1), self.m.constant(U, mask.trailing_zeros()));
            let pointer = self.m.pointer(class::PRIVATE, uint);
            let at = self.m.get(o::ACCESS_CHAIN, pointer, &[at, part]);
            return self.m.put(o::STORE, &[at, value]);
        }
        let old = self.m.get(o::LOAD, self.uint4, &[at]);
        let mut next = 4;
        let words: Vec<u32> = [old, value]
            .into_iter()
            .chain((0..4).map(|i| {
                if mask >> i & 1 == 0 {
                    return i;
                }
                next += 1;
                next - 1
            }))
            .collect();
        let new = self.m.get(o::VECTOR_SHUFFLE, self.uint4, &words);
        self.m.put(o::STORE, &[at, new]);
    }
    /// The number that an index stands for
    fn index(&mut self, o: &Operand, which: usize) -> Done<Id> {
        let index = o.index.get(which).ok_or("an index is missing")?;
        let Some(more) = &index.and else { return Ok(self.m.constant(U, index.at)) };
        let more = self.read(more, U, &[0])?;
        if index.at == 0 {
            return Ok(more);
        }
        let (uint, at) = (self.m.num(U, 1), self.m.constant(U, index.at));
        Ok(self.m.get(o::I_ADD, uint, &[more, at]))
    }
    /// A number that the system gives whole
    fn given(&mut self, number: u32, count: usize, num: Num) -> Id {
        let ty = self.m.num(num, count);
        let id = match self.special.get(&number) {
            Some(&id) => id,
            None => {
                let id = self.built_in(class::INPUT, number, ty);
                self.special.insert(number, id);
                id
            }
        };
        self.m.get(o::LOAD, ty, &[id])
    }
    /// All four parts of a register, and as what
    fn four(&mut self, o: &Operand) -> Done<(Id, Num)> {
        let at = match o.kind {
            kind::TEMP | kind::OUTPUT => self.register(o.kind, o.register()),
            kind::INPUT if self.stage == Stage::Geometry => return self.corner(o),
            kind::INPUT => match self.inputs {
                Registers::Single(of) => self.register(of, o.register()),
                Registers::Array(all) => {
                    let number = self.index(o, 0)?;
                    self.m.get(o::ACCESS_CHAIN, self.private4, &[all, number])
                }
            },
            kind::ARRAY => {
                let all = *self.arrays.get(&o.register()).ok_or("an array that was not declared")?;
                let number = self.index(o, 1)?;
                self.m.get(o::ACCESS_CHAIN, self.private4, &[all, number])
            }
            kind::TABLE => {
                let all = self.table.ok_or("there is no table")?;
                let number = self.index(o, 0)?;
                self.m.get(o::ACCESS_CHAIN, self.private4, &[all, number])
            }
            kind::CONSTANTS => {
                let block = *self.numbers.get(&o.register()).ok_or("numbers that were not declared")?;
                let (number, zero) = (self.index(o, 1)?, self.m.constant(U, 0));
                let float4 = self.m.num(F, 4);
                let pointer = self.m.pointer(class::UNIFORM, float4);
                let at = self.m.get(o::ACCESS_CHAIN, pointer, &[block, zero, number]);
                return Ok((self.m.get(o::LOAD, float4, &[at]), F));
            }
            kind::THREAD | kind::GROUP | kind::THREAD_IN_GROUP => {
                let number = [built_in::THREAD, built_in::GROUP, built_in::IN_GROUP][(o.kind - kind::THREAD) as usize];
                let three = self.given(number, 3, U);
                return Ok((self.m.get(o::VECTOR_SHUFFLE, self.uint4, &[three, three, 0, 1, 2, 2]), U));
            }
            kind::THREAD_FLAT => return Ok((self.same(Stage::Compute, built_in::FLAT, U), U)),
            kind::PRIMITIVE => {
                let four = self.same(Stage::Geometry, built_in::PRIMITIVE, S);
                return Ok((four, S));
            }
            kind::COVERAGE_IN => {
                let int = self.m.num(S, 1);
                let all = self.m.array(int, 1, 0);
                let id = match self.special.get(&built_in::SAMPLE_MASK) {
                    Some(&id) => id,
                    None => {
                        let id = self.built_in(class::INPUT, built_in::SAMPLE_MASK, all);
                        self.m.decorate(id, &[deco::FLAT]);
                        self.special.insert(built_in::SAMPLE_MASK, id);
                        id
                    }
                };
                let all = self.m.get(o::LOAD, all, &[id]);
                let one = self.m.get(o::COMPOSITE_EXTRACT, int, &[all, 0]);
                let int4 = self.m.num(S, 4);
                return Ok((self.m.get(o::COMPOSITE_CONSTRUCT, int4, &[one; 4]), S));
            }
            other => return Err(format!("an operand of an unknown kind: {other}")),
        };
        Ok((self.m.get(o::LOAD, self.uint4, &[at]), U))
    }
    fn same(&mut self, _of: Stage, number: u32, num: Num) -> Id {
        let one = self.given(number, 1, num);
        let four = self.m.num(num, 4);
        self.m.get(o::COMPOSITE_CONSTRUCT, four, &[one; 4])
    }
    /// What a geometry shader gets of one of its corners
    fn corner(&mut self, o: &Operand) -> Done<(Id, Num)> {
        let float4 = self.m.num(F, 4);
        let register = o.index.get(1).ok_or("a corner without a register")?;
        if register.and.is_some() {
            return Err("its inputs are chosen by a number".into());
        }
        let Some(&(all, is_clip)) = self.corners.get(&register.at) else { return Ok((self.m.null(float4), F)) };
        let corner = self.index(o, 0)?;
        if !is_clip {
            let pointer = self.m.pointer(class::INPUT, float4);
            let at = self.m.get(o::ACCESS_CHAIN, pointer, &[all, corner]);
            return Ok((self.m.get(o::LOAD, float4, &[at]), F));
        }
        let place = self.special[&(0x1000 + register.at)];
        let float = self.m.num(F, 1);
        let (pointer, zero) = (self.m.pointer(class::INPUT, float), self.m.constant(F, 0));
        let mut parts = [zero; 4];
        for (i, part) in parts.iter_mut().enumerate().take((place & 15) as usize) {
            let number = self.m.constant(U, (place >> 4) + i as u32);
            let at = self.m.get(o::ACCESS_CHAIN, pointer, &[all, corner, number]);
            *part = self.m.get(o::LOAD, float, &[at]);
        }
        Ok((self.m.get(o::COMPOSITE_CONSTRUCT, float4, &parts), F))
    }
    /// What an operand has for these parts of the one that is written
    fn read(&mut self, o: &Operand, num: Num, parts: &[u8]) -> Done<Id> {
        let count = parts.len();
        let chosen: Vec<u8> = parts.iter().map(|p| o.swizzle[*p as usize]).collect();
        let mut value = if o.kind == kind::NUMBERS {
            let bits: Vec<u32> = chosen.iter().map(|c| o.numbers[*c as usize]).collect();
            self.m.constants(num, &bits)
        } else {
            let (four, is) = self.four(o)?;
            let value = self.choose(four, is, &chosen);
            self.cast(value, is, num, count)
        };
        let ty = self.m.num(num, count);
        if o.absolute {
            value = self.m.function(glsl::F_ABS, ty, &[value]);
        }
        if o.negate {
            value = self.m.get(if num == F { o::F_NEGATE } else { o::S_NEGATE }, ty, &[value]);
        }
        Ok(value)
    }
    fn write(&mut self, to: &Operand, value: Id, num: Num) -> Done {
        let at = match to.kind {
            kind::NULL => return Ok(()),
            kind::TEMP | kind::OUTPUT => self.register(to.kind, to.register()),
            kind::DEPTH | kind::DEPTH_GREATER | kind::DEPTH_LESS => self.register(kind::DEPTH, 0),
            kind::COVERAGE => self.register(kind::COVERAGE, 0),
            kind::ARRAY => {
                let all = *self.arrays.get(&to.register()).ok_or("an array that was not declared")?;
                let number = self.index(to, 1)?;
                self.m.get(o::ACCESS_CHAIN, self.private4, &[all, number])
            }
            other => return Err(format!("writes to an unknown kind: {other}")),
        };
        self.store(at, to.mask, value, num);
        Ok(())
    }
    /// The result of an instruction, between 0 and 1 if it says so
    fn result(&mut self, it: &Instruction, value: Id, num: Num) -> Done {
        let to = &it.operands[0];
        let count = to.mask.count_ones() as usize;
        let value = if it.saturates() { self.saturate(value, num, count) } else { value };
        self.write(to, value, if it.saturates() { F } else { num })
    }
    fn saturate(&mut self, value: Id, num: Num, count: usize) -> Id {
        let value = self.cast(value, num, F, count);
        let ty = self.m.num(F, count);
        let [zero, one] = [0f32, 1.0].map(|n| self.m.constants(F, &vec![n.to_bits(); count]));
        self.m.function(glsl::N_CLAMP, ty, &[value, zero, one])
    }
    /// The same number in all parts
    fn spread(&mut self, one: Id, num: Num, count: usize) -> Id {
        if count == 1 {
            return one;
        }
        let ty = self.m.num(num, count);
        self.m.get(o::COMPOSITE_CONSTRUCT, ty, &vec![one; count])
    }

    // ---- at the end ----

    fn finish_outputs(&mut self) {
        let outs = core::mem::take(&mut self.outs);
        for out in &outs {
            match out {
                Out::Row(register, id, num) => {
                    let at = self.register(kind::OUTPUT, *register);
                    let value = self.m.get(o::LOAD, self.uint4, &[at]);
                    let value = self.cast(value, U, *num, 4);
                    self.m.put(o::STORE, &[*id, value]);
                }
                Out::Position(register, id) => {
                    let at = self.register(kind::OUTPUT, *register);
                    let value = self.m.get(o::LOAD, self.uint4, &[at]);
                    let value = self.cast(value, U, F, 4);
                    self.m.put(o::STORE, &[*id, value]);
                }
                Out::Clip(id, parts) => {
                    let float = self.m.num(F, 1);
                    let pointer = self.m.pointer(class::OUTPUT, float);
                    for (i, (register, part)) in parts.iter().enumerate() {
                        let value = self.part(kind::OUTPUT, *register, *part, F);
                        let number = self.m.constant(U, i as u32);
                        let at = self.m.get(o::ACCESS_CHAIN, pointer, &[*id, number]);
                        self.m.put(o::STORE, &[at, value]);
                    }
                }
                Out::One(register, part, id, num) => {
                    let value = self.part(kind::OUTPUT, *register, *part, *num);
                    self.m.put(o::STORE, &[*id, value]);
                }
                Out::Depth(id) => {
                    let value = self.part(kind::DEPTH, 0, 0, F);
                    self.m.put(o::STORE, &[*id, value]);
                }
                Out::Coverage(id) => {
                    let value = self.part(kind::COVERAGE, 0, 0, S);
                    let int = self.m.num(S, 1);
                    let (pointer, zero) = (self.m.pointer(class::OUTPUT, int), self.m.constant(U, 0));
                    let at = self.m.get(o::ACCESS_CHAIN, pointer, &[*id, zero]);
                    self.m.put(o::STORE, &[at, value]);
                }
            }
        }
        self.outs = outs;
    }
    fn part(&mut self, of: u32, register: u32, part: u32, num: Num) -> Id {
        let at = self.register(of, register);
        let four = self.m.get(o::LOAD, self.uint4, &[at]);
        let one = self.choose(four, U, &[part as u8]);
        self.cast(one, U, num, 1)
    }

    // ---- instructions ----

    /// Does `op` to all sources of a kind, part by part
    fn each(&mut self, it: &Instruction, op: u32, from: Num, to: Num) -> Done<Id> {
        let parts = parts_of(it.operands[0].mask);
        let mut words = vec![];
        for o in &it.operands[1..] {
            words.push(self.read(o, from, &parts)?);
        }
        let ty = self.m.num(to, parts.len());
        let id = self.m.get(op, ty, &words);
        if from == F && self.exact {
            self.m.decorate(id, &[deco::NO_CONTRACTION]);
        }
        Ok(id)
    }
    fn plain(&mut self, it: &Instruction, op: u32, num: Num) -> Done {
        let value = self.each(it, op, num, num)?;
        self.result(it, value, num)
    }
    fn call(&mut self, it: &Instruction, function: u32, num: Num) -> Done {
        let parts = parts_of(it.operands[0].mask);
        let mut words = vec![];
        for o in &it.operands[1..] {
            words.push(self.read(o, num, &parts)?);
        }
        let ty = self.m.num(num, parts.len());
        let value = self.m.function(function, ty, &words);
        self.result(it, value, num)
    }
    fn compare(&mut self, it: &Instruction, op: u32, num: Num) -> Done {
        let parts = parts_of(it.operands[0].mask);
        let (a, b) = (self.read(&it.operands[1], num, &parts)?, self.read(&it.operands[2], num, &parts)?);
        let bools = self.m.bool(parts.len());
        let is = self.m.get(op, bools, &[a, b]);
        let value = self.yes_or_no(is, parts.len());
        self.result(it, value, U)
    }
    fn yes_or_no(&mut self, is: Id, count: usize) -> Id {
        let [yes, no] = [u32::MAX, 0].map(|n| self.m.constants(U, &vec![n; count]));
        let ty = self.m.num(U, count);
        self.m.get(o::SELECT, ty, &[is, yes, no])
    }
    fn is_set(&mut self, value: Id, count: usize) -> Id {
        let (bools, zero) = (self.m.bool(count), self.m.constants(U, &vec![0; count]));
        self.m.get(o::I_NOT_EQUAL, bools, &[value, zero])
    }
    /// What `if`, `breakc` and others ask
    fn condition(&mut self, it: &Instruction) -> Done<Id> {
        let value = self.read(&it.operands[0], U, &[0])?;
        let (bool, zero) = (self.m.bool(1), self.m.constant(U, 0));
        Ok(self.m.get(if it.if_set() { o::I_NOT_EQUAL } else { o::I_EQUAL }, bool, &[value, zero]))
    }
    /// Goes elsewhere if that is so, and on otherwise. `done` ends the block that is there then.
    fn leave_if(&mut self, it: &Instruction, done: impl FnOnce(&mut Self)) -> Done {
        let is = self.condition(it)?;
        let (away, on) = (self.m.id(), self.m.id());
        self.m.put(o::SELECTION_MERGE, &[on, 0]);
        self.m.put(o::BRANCH_IF, &[is, away, on]);
        self.m.label(away);
        done(self);
        self.m.label(on);
        Ok(())
    }
    fn end_block(&mut self, to: Id) {
        if self.is_open {
            self.m.put(o::BRANCH, &[to]);
        }
        self.is_open = false;
    }
    fn begin_block(&mut self, id: Id) {
        self.m.label(id);
        self.is_open = true;
    }
    fn way_out(&self) -> Done<Id> {
        self.blocks.iter().rev().find_map(|b| match b {
            Block::Loop { end, .. } | Block::Switch { end, .. } => Some(*end),
            _ => None,
        }).ok_or("leaves a loop that is not there".into())
    }
    fn way_on(&self) -> Done<Id> {
        self.blocks.iter().rev().find_map(|b| if let Block::Loop { next, .. } = b { Some(*next) } else { None }).ok_or("goes on with a loop that is not there".into())
    }

    fn instruction(&mut self, place: usize, it: &Instruction) -> Done {
        // What comes after a jump is never reached until its block ends.
        if !self.is_open && !matches!(it.op, op::ELSE | op::ENDIF | op::ENDLOOP | op::ENDSWITCH | op::CASE | op::DEFAULT) {
            if it.op == op::RET && self.blocks.is_empty() {
                return Ok(());
            }
            let id = self.m.id();
            self.begin_block(id);
        }
        let os = &it.operands;
        let parts = os.first().map_or(vec![], |o| parts_of(o.mask));
        let count = parts.len();
        match it.op {
            88..=106 | 143 | 155..=162 | op::CUSTOM | op::NOP => {}

            // numbers with a point
            op::ADD => self.plain(it, o::F_ADD, F)?,
            op::MUL => self.plain(it, o::F_MUL, F)?,
            op::DIV => self.plain(it, o::F_DIV, F)?,
            op::MAD => {
                let [a, b, c] = [1, 2, 3].map(|i| self.read(&os[i], F, &parts));
                let ty = self.m.num(F, count);
                let product = self.m.get(o::F_MUL, ty, &[a?, b?]);
                let sum = self.m.get(o::F_ADD, ty, &[product, c?]);
                if self.exact {
                    [product, sum].iter().for_each(|id| self.m.decorate(*id, &[deco::NO_CONTRACTION]));
                }
                self.result(it, sum, F)?;
            }
            op::MIN => self.call(it, glsl::N_MIN, F)?,
            op::MAX => self.call(it, glsl::N_MAX, F)?,
            op::DP2 | op::DP3 | op::DP4 => {
                let n = (it.op - op::DP2 + 2) as usize;
                let (a, b) = (self.read(&os[1], F, &[0, 1, 2, 3][..n])?, self.read(&os[2], F, &[0, 1, 2, 3][..n])?);
                let float = self.m.num(F, 1);
                let one = self.m.get(o::DOT, float, &[a, b]);
                if self.exact {
                    self.m.decorate(one, &[deco::NO_CONTRACTION]);
                }
                let value = self.spread(one, F, count);
                self.result(it, value, F)?;
            }
            op::EXP => self.call(it, glsl::EXP2, F)?,
            op::LOG => self.call(it, glsl::LOG2, F)?,
            op::FRC => self.call(it, glsl::FRACT, F)?,
            op::RSQ => self.call(it, glsl::INVERSE_SQRT, F)?,
            op::SQRT => self.call(it, glsl::SQRT, F)?,
            op::ROUND_NE => self.call(it, glsl::ROUND_EVEN, F)?,
            op::ROUND_NI => self.call(it, glsl::FLOOR, F)?,
            op::ROUND_PI => self.call(it, glsl::CEIL, F)?,
            op::ROUND_Z => self.call(it, glsl::TRUNC, F)?,
            op::RCP => {
                let a = self.read(&os[1], F, &parts)?;
                let (ty, one) = (self.m.num(F, count), self.m.constants(F, &vec![1f32.to_bits(); count]));
                let value = self.m.get(o::F_DIV, ty, &[one, a]);
                self.result(it, value, F)?;
            }
            op::SINCOS => {
                let mut values = vec![];
                for (i, function) in [glsl::SIN, glsl::COS].into_iter().enumerate() {
                    if os[i].kind != kind::NULL {
                        let parts = parts_of(os[i].mask);
                        let a = self.read(&os[2], F, &parts)?;
                        let ty = self.m.num(F, parts.len());
                        values.push((i, self.m.function(function, ty, &[a]), parts.len()));
                    }
                }
                for (i, value, count) in values {
                    let value = if it.saturates() { self.saturate(value, F, count) } else { value };
                    self.write(&os[i], value, F)?;
                }
            }
            op::EQ => self.compare(it, o::F_EQUAL, F)?,
            op::NE => self.compare(it, o::F_NOT_EQUAL, F)?,
            op::LT => self.compare(it, o::F_LESS, F)?,
            op::GE => self.compare(it, o::F_GREATER_EQUAL, F)?,
            op::DERIV_X | op::DERIV_X_COARSE | op::DERIV_X_FINE | op::DERIV_Y | op::DERIV_Y_COARSE | op::DERIV_Y_FINE => {
                let code = match it.op {
                    op::DERIV_X => o::DPDX,
                    op::DERIV_Y => o::DPDY,
                    op::DERIV_X_COARSE => o::DPDX_COARSE,
                    op::DERIV_X_FINE => o::DPDX_FINE,
                    op::DERIV_Y_COARSE => o::DPDY_COARSE,
                    _ => o::DPDY_FINE,
                };
                if code > o::DPDY {
                    self.m.capability(cap::DERIVATIVES);
                }
                self.plain(it, code, F)?;
            }

            // from one kind to the other
            op::FTOU => {
                let a = self.read(&os[1], F, &parts)?;
                // The largest number with a point that still fits
                let [least, most] = [0, 0x4F7F_FFFF].map(|n| self.m.constants(F, &vec![n; count]));
                let (float, uint) = (self.m.num(F, count), self.m.num(U, count));
                let a = self.m.function(glsl::N_CLAMP, float, &[a, least, most]);
                let value = self.m.get(o::F_TO_U, uint, &[a]);
                self.result(it, value, U)?;
            }
            op::FTOI => {
                let a = self.read(&os[1], F, &parts)?;
                let [least, most] = [0xCF00_0000, 0x4EFF_FFFF].map(|n| self.m.constants(F, &vec![n; count]));
                let (float, int, bools) = (self.m.num(F, count), self.m.num(S, count), self.m.bool(count));
                let within = self.m.function(glsl::N_CLAMP, float, &[a, least, most]);
                let (is_number, zero) = (self.m.get(o::F_EQUAL, bools, &[a, a]), self.m.constants(S, &vec![0; count]));
                let value = self.m.get(o::F_TO_S, int, &[within]);
                let value = self.m.get(o::SELECT, int, &[is_number, value, zero]);
                self.result(it, value, S)?;
            }
            op::ITOF => {
                let value = self.each(it, o::S_TO_F, S, F)?;
                self.result(it, value, F)?;
            }
            op::UTOF => {
                let value = self.each(it, o::U_TO_F, U, F)?;
                self.result(it, value, F)?;
            }
            op::F32TOF16 | op::F16TOF32 => {
                let is_packing = it.op == op::F32TOF16;
                let (float2, uint, float) = (self.m.num(F, 2), self.m.num(U, 1), self.m.num(F, 1));
                let mut all = vec![];
                for part in &parts {
                    let a = self.read(&os[1], if is_packing { F } else { U }, &[*part])?;
                    all.push(if is_packing {
                        let zero = self.m.constant(F, 0);
                        let two = self.m.get(o::COMPOSITE_CONSTRUCT, float2, &[a, zero]);
                        self.m.function(glsl::PACK_HALF, uint, &[two])
                    } else {
                        let two = self.m.function(glsl::UNPACK_HALF, float2, &[a]);
                        self.m.get(o::COMPOSITE_EXTRACT, float, &[two, 0])
                    });
                }
                let num = if is_packing { U } else { F };
                let value = self.join(&all, num);
                self.result(it, value, num)?;
            }

            // whole numbers
            op::IADD => self.plain(it, o::I_ADD, U)?,
            op::AND => self.plain(it, o::AND, U)?,
            op::OR => self.plain(it, o::OR, U)?,
            op::XOR => self.plain(it, o::XOR, U)?,
            op::NOT => self.plain(it, o::NOT, U)?,
            op::INEG => self.plain(it, o::S_NEGATE, S)?,
            op::IMAX => self.call(it, glsl::S_MAX, S)?,
            op::IMIN => self.call(it, glsl::S_MIN, S)?,
            op::UMAX => self.call(it, glsl::U_MAX, U)?,
            op::UMIN => self.call(it, glsl::U_MIN, U)?,
            op::IMAD | op::UMAD => {
                let [a, b, c] = [1, 2, 3].map(|i| self.read(&os[i], U, &parts));
                let ty = self.m.num(U, count);
                let product = self.m.get(o::I_MUL, ty, &[a?, b?]);
                let value = self.m.get(o::I_ADD, ty, &[product, c?]);
                self.result(it, value, U)?;
            }
            op::ISHL | op::ISHR | op::USHR => {
                let (a, b) = (self.read(&os[1], U, &parts)?, self.read(&os[2], U, &parts)?);
                let (ty, five) = (self.m.num(U, count), self.m.constants(U, &vec![31; count]));
                let b = self.m.get(o::AND, ty, &[b, five]);
                let value = self.m.get([o::SHIFT_LEFT, o::SHIFT_RIGHT_S, o::SHIFT_RIGHT_U][[op::ISHL, op::ISHR, op::USHR].iter().position(|x| *x == it.op).unwrap()], ty, &[a, b]);
                self.result(it, value, U)?;
            }
            op::IEQ => self.compare(it, o::I_EQUAL, U)?,
            op::INE => self.compare(it, o::I_NOT_EQUAL, U)?,
            op::ILT => self.compare(it, o::S_LESS, S)?,
            op::IGE => self.compare(it, o::S_GREATER_EQUAL, S)?,
            op::ULT => self.compare(it, o::U_LESS, U)?,
            op::UGE => self.compare(it, o::U_GREATER_EQUAL, U)?,
            op::IMUL | op::UMUL | op::UDIV | op::UADDC | op::USUBB => self.two_results(it)?,
            op::COUNTBITS => self.plain(it, o::BIT_COUNT, U)?,
            op::BFREV => self.plain(it, o::BIT_REVERSE, U)?,
            op::FIRSTBIT_LO => self.call(it, glsl::FIND_LSB, U)?,
            op::FIRSTBIT_HI | op::FIRSTBIT_SHI => {
                let a = self.read(&os[1], U, &parts)?;
                let ty = self.m.num(U, count);
                let found = self.m.function(if it.op == op::FIRSTBIT_HI { glsl::FIND_U_MSB } else { glsl::FIND_S_MSB }, ty, &[a]);
                // Direct3D counts from the other end, and has -1 for none too.
                let (none, last) = (self.m.constants(U, &vec![u32::MAX; count]), self.m.constants(U, &vec![31; count]));
                let bools = self.m.bool(count);
                let is_none = self.m.get(o::I_EQUAL, bools, &[found, none]);
                let other = self.m.get(o::I_SUB, ty, &[last, found]);
                let value = self.m.get(o::SELECT, ty, &[is_none, none, other]);
                self.result(it, value, U)?;
            }
            op::UBFE | op::IBFE | op::BFI => self.bits(it, &parts)?,

            // moving
            op::MOV => {
                let num = if os[1].negate || os[1].absolute || it.saturates() { F } else { U };
                let value = self.read(&os[1], num, &parts)?;
                self.result(it, value, num)?;
            }
            op::MOVC => {
                let num = if os[2..].iter().any(|o| o.negate || o.absolute) || it.saturates() { F } else { U };
                let which = self.read(&os[1], U, &parts)?;
                let (a, b) = (self.read(&os[2], num, &parts)?, self.read(&os[3], num, &parts)?);
                let is = self.is_set(which, count);
                let ty = self.m.num(num, count);
                let value = self.m.get(o::SELECT, ty, &[is, a, b]);
                self.result(it, value, num)?;
            }
            op::SWAPC => {
                let mut values = vec![];
                for to in 0..2 {
                    let parts = parts_of(os[to].mask);
                    let which = self.read(&os[2], U, &parts)?;
                    let (a, b) = (self.read(&os[3 + to], U, &parts)?, self.read(&os[4 - to], U, &parts)?);
                    let is = self.is_set(which, parts.len());
                    let ty = self.m.num(U, parts.len());
                    values.push(self.m.get(o::SELECT, ty, &[is, b, a]));
                }
                self.write(&os[0], values[0], U)?;
                self.write(&os[1], values[1], U)?;
            }

            // ways
            op::IF => {
                let is = self.condition(it)?;
                let (then, otherwise, end) = (self.m.id(), self.m.id(), self.m.id());
                self.m.put(o::SELECTION_MERGE, &[end, 0]);
                self.m.put(o::BRANCH_IF, &[is, then, otherwise]);
                self.begin_block(then);
                self.blocks.push(Block::If { otherwise, end, had_else: false });
            }
            op::ELSE => {
                let Some(Block::If { otherwise, end, had_else }) = self.blocks.last_mut() else { return Err("no `if` before it".into()) };
                *had_else = true;
                let (otherwise, end) = (*otherwise, *end);
                self.end_block(end);
                self.begin_block(otherwise);
            }
            op::ENDIF => {
                let Some(Block::If { otherwise, end, had_else }) = self.blocks.pop() else { return Err("no `if` before it".into()) };
                self.end_block(end);
                if !had_else {
                    self.begin_block(otherwise);
                    self.end_block(end);
                }
                self.begin_block(end);
            }
            op::LOOP => {
                let [head, body, next, end] = [(); 4].map(|_| self.m.id());
                self.end_block(head);
                self.m.label(head);
                self.m.put(o::LOOP_MERGE, &[end, next, 0]);
                self.m.put(o::BRANCH, &[body]);
                self.begin_block(body);
                self.blocks.push(Block::Loop { head, next, end });
            }
            op::ENDLOOP => {
                let Some(Block::Loop { head, next, end }) = self.blocks.pop() else { return Err("no `loop` before it".into()) };
                self.end_block(next);
                self.m.label(next);
                self.m.put(o::BRANCH, &[head]);
                self.begin_block(end);
            }
            op::BREAK => {
                let end = self.way_out()?;
                self.end_block(end);
            }
            op::BREAKC => {
                let end = self.way_out()?;
                self.leave_if(it, |me| me.m.put(o::BRANCH, &[end]))?;
            }
            op::CONTINUE => {
                let next = self.way_on()?;
                self.end_block(next);
            }
            op::CONTINUEC => {
                let next = self.way_on()?;
                self.leave_if(it, |me| me.m.put(o::BRANCH, &[next]))?;
            }
            op::SWITCH => self.switch(place, it)?,
            op::CASE | op::DEFAULT => {
                let Some(Block::Switch { cases, at, .. }) = self.blocks.last_mut() else { return Err("no `switch` before it".into()) };
                let label = cases[*at];
                *at += 1;
                // One case that goes on into the next: a jump
                self.end_block(label);
                self.begin_block(label);
            }
            op::ENDSWITCH => {
                let Some(Block::Switch { end, .. }) = self.blocks.pop() else { return Err("no `switch` before it".into()) };
                self.end_block(end);
                self.begin_block(end);
            }
            op::RET => {
                if self.stage != Stage::Geometry {
                    self.finish_outputs();
                }
                self.m.put(o::RETURN, &[]);
                self.is_open = false;
            }
            op::RETC => self.leave_if(it, |me| {
                if me.stage != Stage::Geometry {
                    me.finish_outputs();
                }
                me.m.put(o::RETURN, &[]);
            })?,
            op::DISCARD => {
                self.m.capability(cap::DEMOTE);
                let is = self.condition(it)?;
                let (away, on) = (self.m.id(), self.m.id());
                self.m.put(o::SELECTION_MERGE, &[on, 0]);
                self.m.put(o::BRANCH_IF, &[is, away, on]);
                self.m.label(away);
                // The pixel is not drawn, but its neighbours may still look at what it calculates.
                self.m.put(o::DEMOTE, &[]);
                self.m.put(o::BRANCH, &[on]);
                self.m.label(on);
            }
            op::EMIT | op::EMIT_STREAM | op::EMIT_CUT | op::EMIT_CUT_STREAM => {
                if os.first().is_some_and(|o| o.register() != 0) {
                    return Err("several streams of corners".into());
                }
                self.finish_outputs();
                self.m.put(o::EMIT_VERTEX, &[]);
                if matches!(it.op, op::EMIT_CUT | op::EMIT_CUT_STREAM) {
                    self.m.put(o::END_PRIMITIVE, &[]);
                }
            }
            op::CUT | op::CUT_STREAM => self.m.put(o::END_PRIMITIVE, &[]),
            op::SYNC => {
                let flags = it.word >> 11 & 15;
                let [group, device] = [2, 1].map(|n| self.m.constant(U, n));
                // Memory of the group, and buffers and images
                let of = if flags & 2 != 0 { 0x108 } else { 8 } | if flags & 12 != 0 { 0x840 } else { 0 };
                let of = self.m.constant(U, of);
                let wide = if flags & 8 != 0 { device } else { group };
                if flags & 1 != 0 {
                    self.m.put(o::CONTROL_BARRIER, &[group, wide, of]);
                } else {
                    self.m.put(o::MEMORY_BARRIER, &[wide, of]);
                }
            }

            // pictures and buffers
            op::SAMPLE | op::SAMPLE_B | op::SAMPLE_L | op::SAMPLE_D | op::SAMPLE_C | op::SAMPLE_C_LZ | op::GATHER | op::GATHER_C | op::GATHER_PO | op::GATHER_PO_C => self.sample(it)?,
            op::LD | op::LD_MS => self.fetch(it)?,
            op::RESINFO => self.size(it)?,
            op::SAMPLE_INFO => {
                let picture = *self.pictures.get(&os[1].register()).ok_or("the samples of something else")?;
                self.m.capability(cap::QUERY);
                let (image, _) = self.image(&picture, false)?;
                let uint = self.m.num(U, 1);
                let samples = self.m.get(o::QUERY_SAMPLES, uint, &[image]);
                let zero = self.m.constant(U, 0);
                let four = self.join(&[samples, zero, zero, zero], U);
                let is_whole = it.word >> 11 & 1 != 0;
                let value = self.swizzled(four, U, &os[1], &parts);
                if is_whole {
                    self.result(it, value, U)?;
                } else {
                    let ty = self.m.num(F, count);
                    let value = self.m.get(o::U_TO_F, ty, &[value]);
                    self.result(it, value, F)?;
                }
            }
            op::BUFINFO => {
                let of = (os[1].kind, os[1].register());
                let uint = self.m.num(U, 1);
                let size = if let Some(Bytes::Far(word, stride)) = self.rows.get(&of).copied() {
                    let size = self.push_word(word + 2);
                    let stride = self.m.constant(U, stride.max(1));
                    self.m.get(o::U_DIV, uint, &[size, stride])
                } else {
                    let picture = *self.pictures.get(&of.1).ok_or("the size of something else")?;
                    self.m.capability(cap::QUERY);
                    let (image, _) = self.image(&picture, false)?;
                    self.m.get(o::QUERY_SIZE, uint, &[image])
                };
                let value = self.spread(size, U, count);
                self.result(it, value, U)?;
            }
            op::LOD => {
                let picture = *self.pictures.get(&os[2].register()).ok_or("a picture that was not declared")?;
                self.m.capability(cap::QUERY);
                let (_, _, _, places, _) = form(picture.dimension).unwrap();
                let places = if matches!(picture.dimension, 7 | 8 | 10) { places - 1 } else { places };
                let at = self.read(&os[1], F, &[0, 1, 2, 3][..places])?;
                let (image, ty) = self.image(&picture, false)?;
                let both = self.with_sampler(image, ty, &os[3])?;
                let (float2, zero) = (self.m.num(F, 2), self.m.constant(F, 0));
                let two = self.m.get(o::QUERY_LOD, float2, &[both, at]);
                let float = self.m.num(F, 1);
                let [x, y] = [0, 1].map(|i| self.m.get(o::COMPOSITE_EXTRACT, float, &[two, i]));
                let four = self.join(&[x, y, zero, zero], F);
                let value = self.swizzled(four, F, &os[2], &parts);
                self.result(it, value, F)?;
            }
            op::LD_WRITTEN => {
                let picture = *self.written.get(&os[2].register()).ok_or("something to write to that was not declared")?;
                self.m.capability(cap::READ_ANY);
                let (image, _) = self.image(&picture, true)?;
                let places = form(picture.dimension).unwrap().3;
                let at = self.read(&os[1], U, &[0, 1, 2, 3][..places])?;
                let ty = self.m.num(picture.num, 4);
                let four = self.m.get(o::IMAGE_READ, ty, &[image, at]);
                let value = self.swizzled(four, picture.num, &os[2], &parts);
                self.result(it, value, picture.num)?;
            }
            op::STORE_WRITTEN => {
                let picture = *self.written.get(&os[0].register()).ok_or("something to write to that was not declared")?;
                self.m.capability(cap::WRITE_ANY);
                let places = form(picture.dimension).unwrap().3;
                let at = self.read(&os[1], U, &[0, 1, 2, 3][..places])?;
                let value = self.read(&os[2], picture.num, &[0, 1, 2, 3])?;
                let (image, _) = self.image(&picture, true)?;
                self.m.put(o::IMAGE_WRITE, &[image, at, value]);
            }
            op::LD_RAW | op::LD_ROWS => {
                let from = &os[os.len() - 1];
                let at = self.place_in(from, &os[1..os.len() - 1])?;
                let mut all = vec![];
                for part in &parts {
                    all.push(self.load_word(from, at, from.swizzle[*part as usize].into())?);
                }
                let value = self.join(&all, U);
                self.result(it, value, U)?;
            }
            op::STORE_RAW | op::STORE_ROWS => {
                let at = self.place_in(&os[0], &os[1..os.len() - 1])?;
                for (i, part) in parts.iter().enumerate() {
                    let value = self.read(&os[os.len() - 1], U, &[*part])?;
                    self.store_word(&os[0], at, i as u32, value)?;
                }
            }
            169..=177 | 180..=189 => self.atomic(it)?,
            other => return Err(format!("it is not known: {other}")),
        }
        Ok(())
    }

    fn join(&mut self, all: &[Id], num: Num) -> Id {
        if let [one] = all {
            return *one;
        }
        let ty = self.m.num(num, all.len());
        self.m.get(o::COMPOSITE_CONSTRUCT, ty, all)
    }
    /// Of a picture's four numbers those that its operand names, for these parts of the register that is written
    fn swizzled(&mut self, four: Id, num: Num, of: &Operand, parts: &[u8]) -> Id {
        let chosen: Vec<u8> = parts.iter().map(|p| of.swizzle[*p as usize]).collect();
        self.choose(four, num, &chosen)
    }
    fn two_results(&mut self, it: &Instruction) -> Done {
        let os = &it.operands;
        let num = if it.op == op::IMUL { S } else { U };
        let mut values = vec![];
        for to in 0..2 {
            if os[to].kind == kind::NULL {
                continue;
            }
            let parts = parts_of(os[to].mask);
            let (a, b) = (self.read(&os[2], num, &parts)?, self.read(&os[3], num, &parts)?);
            let ty = self.m.num(num, parts.len());
            let value = match it.op {
                // The upper half, and the lower one
                op::IMUL | op::UMUL if to == 1 => self.m.get(o::I_MUL, ty, &[a, b]),
                op::IMUL | op::UMUL => {
                    let both = self.m.pair(ty);
                    let both = self.m.get(if num == S { o::S_MUL_EXTENDED } else { o::U_MUL_EXTENDED }, both, &[a, b]);
                    self.m.get(o::COMPOSITE_EXTRACT, ty, &[both, 1])
                }
                op::UDIV => {
                    // By zero: all bits
                    let (bools, zero, all) = (self.m.bool(parts.len()), self.m.constants(U, &vec![0; parts.len()]), self.m.constants(U, &vec![u32::MAX; parts.len()]));
                    let one = self.m.constants(U, &vec![1; parts.len()]);
                    let is_zero = self.m.get(o::I_EQUAL, bools, &[b, zero]);
                    let b = self.m.get(o::SELECT, ty, &[is_zero, one, b]);
                    let value = self.m.get(if to == 0 { o::U_DIV } else { o::U_MOD }, ty, &[a, b]);
                    self.m.get(o::SELECT, ty, &[is_zero, all, value])
                }
                _ => {
                    let both = self.m.pair(ty);
                    let both = self.m.get(if it.op == op::UADDC { o::I_ADD_CARRY } else { o::I_SUB_BORROW }, both, &[a, b]);
                    self.m.get(o::COMPOSITE_EXTRACT, ty, &[both, to as u32])
                }
            };
            values.push((to, value));
        }
        for (to, value) in values {
            self.write(&os[to], value, num)?;
        }
        Ok(())
    }
    /// Takes some bits out of a number, or puts them in. Vulkan wants the same count and place for all parts.
    fn bits(&mut self, it: &Instruction, parts: &[u8]) -> Done {
        let (uint, five, whole) = (self.m.num(U, 1), self.m.constant(U, 31), self.m.constant(U, 32));
        let bool = self.m.bool(1);
        let mut all = vec![];
        for part in parts {
            let [width, at] = [1, 2].map(|i| self.read(&it.operands[i], U, &[*part]));
            let (width, at) = (self.m.get(o::AND, uint, &[width?, five]), self.m.get(o::AND, uint, &[at?, five]));
            // Not beyond the last bit
            let left = self.m.get(o::I_SUB, uint, &[whole, at]);
            let width = self.m.function(glsl::U_MIN, uint, &[width, left]);
            let from = self.read(&it.operands[3], U, &[*part])?;
            all.push(if it.op == op::BFI {
                let base = self.read(&it.operands[4], U, &[*part])?;
                self.m.get(o::BIT_INSERT, uint, &[base, from, at, width])
            } else {
                let value = self.m.get(if it.op == op::UBFE { o::BIT_EXTRACT_U } else { o::BIT_EXTRACT_S }, uint, &[from, at, width]);
                let zero = self.m.constant(U, 0);
                let is_none = self.m.get(o::I_EQUAL, bool, &[width, zero]);
                self.m.get(o::SELECT, uint, &[is_none, zero, value])
            });
        }
        let value = self.join(&all, U);
        self.result(it, value, U)
    }
    fn switch(&mut self, place: usize, it: &Instruction) -> Done {
        let (mut depth, mut cases, mut words, mut otherwise) = (0, vec![], vec![], None);
        for it in &self.from.code[place + 1..] {
            match it.op {
                op::SWITCH => depth += 1,
                op::ENDSWITCH if depth == 0 => break,
                op::ENDSWITCH => depth -= 1,
                op::CASE if depth == 0 => {
                    let label = self.m.id();
                    words.extend([it.operands[0].numbers[0], label]);
                    cases.push(label);
                }
                op::DEFAULT if depth == 0 => {
                    let label = self.m.id();
                    otherwise = Some(label);
                    cases.push(label);
                }
                _ => {}
            }
        }
        let end = self.m.id();
        let value = self.read(&it.operands[0], U, &[0])?;
        self.m.put(o::SELECTION_MERGE, &[end, 0]);
        self.m.put(o::SWITCH, &[&[value, otherwise.unwrap_or(end)], &words[..]].concat());
        self.is_open = false;
        self.blocks.push(Block::Switch { cases, at: 0, end });
        Ok(())
    }

    // ---- pictures ----

    /// The image that is bound, and its type
    fn image(&mut self, p: &Picture, is_written: bool) -> Done<(Id, Id)> {
        self.image_as(p, is_written, false)
    }
    fn image_as(&mut self, p: &Picture, is_written: bool, compares: bool) -> Done<(Id, Id)> {
        let (dimension, is_array, has_samples, ..) = form(p.dimension).unwrap();
        let ty = self.m.image(p.num, [dimension, compares as u32, is_array, has_samples, if is_written { 2 } else { 1 }, 0]);
        let is_buffer = p.dimension == 1;
        let (binding, capability) = match (is_written, is_buffer) {
            (false, false) => (row::IMAGES, cap::IMAGES_INDEXED),
            (false, true) => (row::TEXELS, cap::TEXELS_INDEXED),
            (true, false) => (row::WRITTEN_IMAGES, cap::WRITTEN_INDEXED),
            (true, true) => (row::WRITTEN_TEXELS, cap::WRITTEN_TEXELS_INDEXED),
        };
        self.m.capability(capability);
        match p.dimension {
            1 => self.m.capability(if is_written { cap::WRITTEN_TEXELS } else { cap::TEXELS }),
            2 | 7 => self.m.capability(if is_written { cap::IMAGE_1D } else { cap::SAMPLED_1D }),
            10 => self.m.capability(cap::CUBE_ARRAY),
            _ => {}
        }
        let all = self.in_row(binding, class::UNIFORM_CONSTANT, ty);
        let number = self.push_word(p.word);
        let pointer = self.m.pointer(class::UNIFORM_CONSTANT, ty);
        let at = self.m.get(o::ACCESS_CHAIN, pointer, &[all, number]);
        Ok((self.m.get(o::LOAD, ty, &[at]), ty))
    }
    fn with_sampler(&mut self, image: Id, ty: Id, sampler: &Operand) -> Done<Id> {
        let half = *self.samplers.get(&sampler.register()).ok_or("a sampler that was not declared")?;
        let (word, uint) = (self.push_word(half / 2), self.m.num(U, 1));
        let number = if half % 2 == 0 {
            let low = self.m.constant(U, 0xFFFF);
            self.m.get(o::AND, uint, &[word, low])
        } else {
            let sixteen = self.m.constant(U, 16);
            self.m.get(o::SHIFT_RIGHT_U, uint, &[word, sixteen])
        };
        self.m.capability(cap::IMAGES_INDEXED);
        let one = self.m.sampler();
        let all = self.in_row(row::SAMPLERS, class::UNIFORM_CONSTANT, one);
        let pointer = self.m.pointer(class::UNIFORM_CONSTANT, one);
        let at = self.m.get(o::ACCESS_CHAIN, pointer, &[all, number]);
        let sampler = self.m.get(o::LOAD, one, &[at]);
        let both = self.m.sampled(ty);
        Ok(self.m.get(o::SAMPLED_IMAGE, both, &[image, sampler]))
    }
    /// How far from the place it looks, as a constant. None for right there
    fn offset(&mut self, it: &Instruction, count: usize) -> Option<Id> {
        if count == 0 || it.offset[..count].iter().all(|n| *n == 0) {
            return None;
        }
        Some(self.m.constants(S, &it.offset[..count].iter().map(|n| *n as u32).collect::<Vec<_>>()))
    }
    fn sample(&mut self, it: &Instruction) -> Done {
        const BIAS: u32 = 1;
        const LOD: u32 = 2;
        const GRADIENT: u32 = 4;
        const CONST_OFFSET: u32 = 8;
        const OFFSET: u32 = 16;
        let mut os: Vec<&Operand> = it.operands.iter().collect();
        // These have a place for the distance behind that of the place.
        let moved = if matches!(it.op, op::GATHER_PO | op::GATHER_PO_C) { Some(os.remove(2)) } else { None };
        let picture = *self.pictures.get(&os[2].register()).ok_or("a picture that was not declared")?;
        let compares = matches!(it.op, op::SAMPLE_C | op::SAMPLE_C_LZ | op::GATHER_C | op::GATHER_PO_C);
        let gathers = matches!(it.op, op::GATHER | op::GATHER_C | op::GATHER_PO | op::GATHER_PO_C);
        let (_, _, _, places, distances) = form(picture.dimension).unwrap();
        let (image, ty) = self.image_as(&picture, false, compares)?;
        let both = self.with_sampler(image, ty, os[3])?;
        let at = self.read(os[1], F, &[0, 1, 2, 3][..places])?;
        let mut words = vec![both, at];
        if compares {
            words.push(self.read(os[4], F, &[0])?);
        } else if gathers {
            words.push(self.m.constant(S, os[3].swizzle[0].into()));
        }
        // Only pixel shaders know how large a pixel is.
        let is_pixel = self.stage == Stage::Pixel;
        let (mut mask, mut more) = (0, vec![]);
        match it.op {
            op::SAMPLE_B if is_pixel => (mask, more) = (BIAS, vec![self.read(os[4], F, &[0])?]),
            op::SAMPLE_L => (mask, more) = (LOD, vec![self.read(os[4], F, &[0])?]),
            op::SAMPLE_D => (mask, more) = (GRADIENT, vec![self.read(os[4], F, &[0, 1, 2][..distances.max(if picture.dimension == 6 { 3 } else { 0 })])?, self.read(os[5], F, &[0, 1, 2][..distances.max(if picture.dimension == 6 { 3 } else { 0 })])?]),
            _ if gathers => {}
            _ if it.op == op::SAMPLE_C_LZ || !is_pixel => (mask, more) = (LOD, vec![self.m.constant(F, 0)]),
            _ => {}
        }
        if let Some(by) = moved {
            self.m.capability(cap::GATHER_EXTENDED);
            mask |= OFFSET;
            more.push(self.read(by, S, &[0, 1])?);
        } else if let Some(by) = self.offset(it, distances) {
            mask |= CONST_OFFSET;
            more.push(by);
        }
        if mask != 0 {
            words.push(mask);
            words.extend(more);
        }
        let parts = parts_of(os[0].mask);
        let is_explicit = mask & (LOD | GRADIENT) != 0;
        if compares && !gathers {
            let float = self.m.num(F, 1);
            let one = self.m.get(if is_explicit { o::SAMPLE_DREF_LOD } else { o::SAMPLE_DREF }, float, &words);
            let value = self.spread(one, F, parts.len());
            return self.result(it, value, F);
        }
        let code = match (gathers, compares) {
            (true, true) => o::DREF_GATHER,
            (true, false) => o::GATHER,
            _ if is_explicit => o::SAMPLE_LOD,
            _ => o::SAMPLE,
        };
        let four = self.m.num(picture.num, 4);
        let four = self.m.get(code, four, &words);
        let value = self.swizzled(four, picture.num, os[2], &parts);
        self.result(it, value, picture.num)
    }
    fn fetch(&mut self, it: &Instruction) -> Done {
        let os = &it.operands;
        let picture = *self.pictures.get(&os[2].register()).ok_or("a picture that was not declared")?;
        let (_, _, has_samples, places, distances) = form(picture.dimension).unwrap();
        let (image, _) = self.image(&picture, false)?;
        let at = self.read(&os[1], S, &[0, 1, 2, 3][..places])?;
        let mut words = vec![image, at];
        let (mut mask, mut more) = (0, vec![]);
        if picture.dimension != 1 && has_samples == 0 {
            (mask, more) = (2, vec![self.read(&os[1], S, &[3])?]);
        }
        if let Some(by) = self.offset(it, distances) {
            mask |= 8;
            more.push(by);
        }
        if has_samples != 0 {
            mask |= 64;
            more.push(if it.op == op::LD_MS { self.read(&os[3], S, &[0])? } else { self.m.constant(S, 0) });
        }
        if mask != 0 {
            words.push(mask);
            words.extend(more);
        }
        let four = self.m.num(picture.num, 4);
        let four = self.m.get(o::FETCH, four, &words);
        let value = self.swizzled(four, picture.num, &os[2], &parts_of(os[0].mask));
        self.result(it, value, picture.num)
    }
    /// How large a picture is, and how many sizes of it there are
    fn size(&mut self, it: &Instruction) -> Done {
        let os = &it.operands;
        self.m.capability(cap::QUERY);
        let is_written = os[2].kind == kind::WRITTEN;
        let picture = *if is_written { &self.written } else { &self.pictures }.get(&os[2].register()).ok_or("a picture that was not declared")?;
        let (_, is_array, has_samples, places, _) = form(picture.dimension).unwrap();
        // Cubes are flat for this.
        let count = if matches!(picture.dimension, 6 | 10) { places - 1 } else { places };
        let (image, _) = self.image(&picture, is_written)?;
        let (ty, uint) = (self.m.num(U, count), self.m.num(U, 1));
        let one = self.m.constant(U, 1);
        let (sides, levels) = if is_written || has_samples != 0 {
            (self.m.get(o::QUERY_SIZE, ty, &[image]), one)
        } else {
            let level = self.read(&os[1], U, &[0])?;
            (self.m.get(o::QUERY_SIZE_LOD, ty, &[image, level]), self.m.get(o::QUERY_LEVELS, uint, &[image]))
        };
        let as_what = it.word >> 11 & 3; // 0: with a point, 1: one divided by it, 2: whole
        let float = self.m.num(F, 1);
        let none = self.m.constant(U, 0);
        let mut all = [none, none, none, levels];
        for (i, to) in all.iter_mut().enumerate().take(count) {
            *to = if count == 1 { sides } else { self.m.get(o::COMPOSITE_EXTRACT, uint, &[sides, i as u32]) };
        }
        let num = if as_what == 2 { U } else { F };
        if num == F {
            for (i, to) in all.iter_mut().enumerate() {
                *to = self.m.get(o::U_TO_F, float, &[*to]);
                if as_what == 1 && i < count - is_array as usize {
                    let one = self.m.constant(F, 1f32.to_bits());
                    *to = self.m.get(o::F_DIV, float, &[one, *to]);
                }
            }
        }
        let four = self.join(&all, num);
        let value = self.swizzled(four, num, &os[2], &parts_of(os[0].mask));
        self.result(it, value, num)
    }

    // ---- bytes ----

    /// The byte that one or two operands name: a place, or a row and a place in it
    fn place_in(&mut self, of: &Operand, at: &[Operand]) -> Done<Id> {
        let uint = self.m.num(U, 1);
        let first = self.read(&at[0], U, &[0])?;
        let Some(second) = at.get(1) else { return Ok(first) };
        let (Bytes::Far(_, stride) | Bytes::Shared(_, stride, _)) = *self.rows.get(&(of.kind, of.register())).ok_or("a buffer that was not declared")?;
        let second = self.read(second, U, &[0])?;
        let stride = self.m.constant(U, stride);
        let row = self.m.get(o::I_MUL, uint, &[first, stride]);
        Ok(self.m.get(o::I_ADD, uint, &[row, second]))
    }
    /// A pointer to the word so many behind this byte, and whether it is there
    fn word_at(&mut self, of: &Operand, at: Id, more: u32) -> Done<(Id, Id, bool)> {
        let from = *self.rows.get(&(of.kind, of.register())).ok_or("a buffer that was not declared")?;
        let (uint, bool) = (self.m.num(U, 1), self.m.bool(1));
        let at = if more == 0 {
            at
        } else {
            let more = self.m.constant(U, more * 4);
            self.m.get(o::I_ADD, uint, &[at, more])
        };
        let (two, zero) = (self.m.constant(U, 2), self.m.constant(U, 0));
        let number = self.m.get(o::SHIFT_RIGHT_U, uint, &[at, two]);
        let size = match from {
            Bytes::Shared(_, _, size) => self.m.constant(U, size / 4),
            Bytes::Far(word, _) => {
                let size = self.push_word(word + 2);
                self.m.get(o::SHIFT_RIGHT_U, uint, &[size, two])
            }
        };
        let is_there = self.m.get(o::U_LESS, bool, &[number, size]);
        // There is always a first one.
        let number = self.m.get(o::SELECT, uint, &[is_there, number, zero]);
        Ok(match from {
            Bytes::Shared(id, ..) => {
                let pointer = self.m.pointer(class::WORKGROUP, uint);
                (self.m.get(o::ACCESS_CHAIN, pointer, &[id, number]), is_there, false)
            }
            Bytes::Far(word, _) => {
                self.m.capability(cap::PHYSICAL);
                let (low, high) = (self.push_word(word), self.push_word(word + 1));
                let uint2 = self.m.num(U, 2);
                let address = self.m.get(o::COMPOSITE_CONSTRUCT, uint2, &[low, high]);
                let all = self.m.endless(uint, 4);
                let block = self.m.block(all);
                let to_block = self.m.pointer(class::PHYSICAL, block);
                let block = self.m.get(o::BITCAST, to_block, &[address]);
                let pointer = self.m.pointer(class::PHYSICAL, uint);
                (self.m.get(o::ACCESS_CHAIN, pointer, &[block, zero, number]), is_there, true)
            }
        })
    }
    fn load_word(&mut self, of: &Operand, at: Id, more: u32) -> Done<Id> {
        let (at, is_there, is_far) = self.word_at(of, at, more)?;
        let (uint, zero) = (self.m.num(U, 1), self.m.constant(U, 0));
        let value = self.m.get(o::LOAD, uint, &[at, 2, 4][..if is_far { 3 } else { 1 }]);
        Ok(self.m.get(o::SELECT, uint, &[is_there, value, zero]))
    }
    /// Does something only if the word is there
    fn if_there(&mut self, is_there: Id, does: impl FnOnce(&mut Self)) {
        let (then, on) = (self.m.id(), self.m.id());
        self.m.put(o::SELECTION_MERGE, &[on, 0]);
        self.m.put(o::BRANCH_IF, &[is_there, then, on]);
        self.m.label(then);
        does(self);
        self.m.put(o::BRANCH, &[on]);
        self.m.label(on);
    }
    fn store_word(&mut self, of: &Operand, at: Id, more: u32, value: Id) -> Done {
        let (at, is_there, is_far) = self.word_at(of, at, more)?;
        self.if_there(is_there, |me| me.m.put(o::STORE, &[at, value, 2, 4][..if is_far { 4 } else { 2 }]));
        Ok(())
    }
    fn atomic(&mut self, it: &Instruction) -> Done {
        let gives_old = it.op >= op::IMM_ATOMIC_IADD;
        let (to, os) = if gives_old { (Some(&it.operands[0]), &it.operands[1..]) } else { (None, &it.operands[..]) };
        let code = match it.op {
            op::ATOMIC_AND | op::IMM_ATOMIC_AND => o::ATOMIC_AND,
            op::ATOMIC_OR | op::IMM_ATOMIC_OR => o::ATOMIC_OR,
            op::ATOMIC_XOR | op::IMM_ATOMIC_XOR => o::ATOMIC_XOR,
            op::ATOMIC_IADD | op::IMM_ATOMIC_IADD => o::ATOMIC_I_ADD,
            op::ATOMIC_IMAX | op::IMM_ATOMIC_IMAX => o::ATOMIC_S_MAX,
            op::ATOMIC_IMIN | op::IMM_ATOMIC_IMIN => o::ATOMIC_S_MIN,
            op::ATOMIC_UMAX | op::IMM_ATOMIC_UMAX => o::ATOMIC_U_MAX,
            op::ATOMIC_UMIN | op::IMM_ATOMIC_UMIN => o::ATOMIC_U_MIN,
            op::IMM_ATOMIC_EXCH => o::ATOMIC_EXCHANGE,
            op::IMM_ATOMIC_CMP_EXCH => o::ATOMIC_COMPARE_EXCHANGE,
            other => return Err(format!("it is not known: {other}")),
        };
        let of = &os[0];
        let (uint, zero) = (self.m.num(U, 1), self.m.constant(U, 0));
        let (pointer, is_there) = if let Some(picture) = self.written.get(&of.register()).copied().filter(|_| of.kind == kind::WRITTEN) {
            // Whole numbers of 32 bits are the only ones for this, and their form has to be said.
            if picture.num == F {
                return Err("counts in a picture of numbers with a point".into());
            }
            let places = form(picture.dimension).unwrap().3;
            let at = self.read(&os[1], U, &[0, 1, 2, 3][..places])?;
            let (dimension, is_array, ..) = form(picture.dimension).unwrap();
            let ty = self.m.image(picture.num, [dimension, 0, is_array, 0, 2, if picture.num == U { 33 } else { 24 }]);
            let is_buffer = picture.dimension == 1;
            self.m.capability(if is_buffer { cap::WRITTEN_TEXELS_INDEXED } else { cap::WRITTEN_INDEXED });
            if is_buffer {
                self.m.capability(cap::WRITTEN_TEXELS);
            }
            let all = self.in_row(if is_buffer { row::WRITTEN_TEXELS } else { row::WRITTEN_IMAGES }, class::UNIFORM_CONSTANT, ty);
            let number = self.push_word(picture.word);
            let to_image = self.m.pointer(class::UNIFORM_CONSTANT, ty);
            let image = self.m.get(o::ACCESS_CHAIN, to_image, &[all, number]);
            let one = self.m.num(picture.num, 1);
            let to_texel = self.m.pointer(class::IMAGE, one);
            (self.m.get(o::IMAGE_TEXEL_POINTER, to_texel, &[image, at, zero]), None)
        } else {
            let place = &os[1];
            let has_rows = matches!(self.rows.get(&(of.kind, of.register())), Some(Bytes::Far(_, 1..) | Bytes::Shared(_, 1.., _)));
            // A row and a place in it are two parts of one operand here.
            let at = if has_rows {
                let second = Operand { swizzle: [place.swizzle[1]; 4], ..place.clone() };
                self.place_in(of, &[place.clone(), second])?
            } else {
                self.place_in(of, core::slice::from_ref(place))?
            };
            let (pointer, is_there, _) = self.word_at(of, at, 0)?;
            (pointer, Some(is_there))
        };
        let num = self.written.get(&of.register()).filter(|_| of.kind == kind::WRITTEN).map_or(U, |p| p.num);
        let one = self.m.num(num, 1);
        let (wide, rules) = (self.m.constant(U, if of.kind == kind::SHARED { 2 } else { 1 }), zero);
        let mut words = vec![pointer, wide, rules];
        if code == o::ATOMIC_COMPARE_EXCHANGE {
            // Direct3D names what it compares with first, Vulkan last.
            let (with, new) = (self.read(&os[2], num, &[0])?, self.read(&os[3], num, &[0])?);
            words.extend([rules, new, with]);
        } else {
            words.push(self.read(&os[2], num, &[0])?);
        }
        let store = self.private();
        let does = |me: &mut Self| {
            let old = me.m.get(code, one, &words);
            let old = me.cast(old, num, U, 1);
            let four = me.spread(old, U, 4);
            me.m.put(o::STORE, &[store, four]);
        };
        match is_there {
            Some(is_there) => {
                // The variable may hold the last one's.
                let none = self.m.null(self.uint4);
                self.m.put(o::STORE, &[store, none]);
                self.if_there(is_there, |me| does(me));
            }
            None => does(self),
        }
        if let Some(to) = to {
            let four = self.m.get(o::LOAD, self.uint4, &[store]);
            let value = self.m.get(o::COMPOSITE_EXTRACT, uint, &[four, 0]);
            let value = self.spread(value, U, to.mask.count_ones() as usize);
            self.write(to, value, U)?;
        }
        Ok(())
    }
}

/// The numbers of the bits
fn parts_of(mask: u8) -> Vec<u8> {
    (0..4).filter(|i| mask >> i & 1 != 0).collect()
}
/// Registers and parts of them, one after the other
fn parts(of: &[(u32, u8)]) -> Vec<(u32, u32)> {
    let mut of = of.to_vec();
    of.sort_unstable();
    of.iter().flat_map(|&(register, mask)| parts_of(mask).into_iter().map(move |p| (register, p.into()))).collect()
}
/// What kind of numbers a picture holds: `D3D_RESOURCE_RETURN_TYPE` of its first part
fn num_of(kinds: u32) -> Num {
    match kinds & 15 {
        3 => S,
        4 => U,
        _ => F,
    }
}
