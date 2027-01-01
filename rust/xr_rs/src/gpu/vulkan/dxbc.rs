//! Reads the machine code of Direct3D's shaders (`*_4_0` to `*_5_0`): the container, what goes in and out, and the instructions.
//! Nothing here knows Vulkan. Numbers are those of Microsoft's `d3d11TokenizedProgramFormat.hpp`.

/// Which kind of shader it is, as its first word says
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    Pixel,
    Vertex,
    Geometry,
    Hull,
    Domain,
    Compute,
}
/// A value that goes in or out
#[derive(Clone, PartialEq, Debug)]
pub struct Value {
    pub name: String,
    pub number: u32,
    /// `D3D_NAME`: 0 is a value of the shaders' own
    pub system: u32,
    /// 1: whole, 2: whole with a sign, 3: with a point
    pub kind: u32,
    pub register: u32,
    pub mask: u8,
}
pub struct Shader {
    pub stage: Stage,
    pub inputs: Vec<Value>,
    pub outputs: Vec<Value>,
    pub code: Vec<Instruction>,
}

/// What an operand is, as far as the game's shaders have it
pub mod kind {
    pub const TEMP: u32 = 0;
    pub const INPUT: u32 = 1;
    pub const OUTPUT: u32 = 2;
    pub const ARRAY: u32 = 3;
    pub const NUMBERS: u32 = 4;
    pub const SAMPLER: u32 = 6;
    pub const RESOURCE: u32 = 7;
    pub const CONSTANTS: u32 = 8;
    pub const TABLE: u32 = 9;
    pub const PRIMITIVE: u32 = 11;
    pub const DEPTH: u32 = 12;
    pub const NULL: u32 = 13;
    pub const COVERAGE: u32 = 15;
    pub const WRITTEN: u32 = 30;
    pub const SHARED: u32 = 31;
    pub const THREAD: u32 = 32;
    pub const GROUP: u32 = 33;
    pub const THREAD_IN_GROUP: u32 = 34;
    pub const COVERAGE_IN: u32 = 35;
    pub const THREAD_FLAT: u32 = 36;
    pub const DEPTH_GREATER: u32 = 38;
    pub const DEPTH_LESS: u32 = 39;
}
/// Instructions by their numbers
#[rustfmt::skip]
pub mod op {
    macro_rules! ops { ($($name:ident $number:literal,)*) => { $(pub const $name: u32 = $number;)* } }
    ops! {
        ADD 0, AND 1, BREAK 2, BREAKC 3, CASE 6, CONTINUE 7, CONTINUEC 8, CUT 9, DEFAULT 10, DERIV_X 11, DERIV_Y 12, DISCARD 13, DIV 14,
        DP2 15, DP3 16, DP4 17, ELSE 18, EMIT 19, EMIT_CUT 20, ENDIF 21, ENDLOOP 22, ENDSWITCH 23, EQ 24, EXP 25, FRC 26, FTOI 27, FTOU 28,
        GE 29, IADD 30, IF 31, IEQ 32, IGE 33, ILT 34, IMAD 35, IMAX 36, IMIN 37, IMUL 38, INE 39, INEG 40, ISHL 41, ISHR 42, ITOF 43,
        LD 45, LD_MS 46, LOG 47, LOOP 48, LT 49, MAD 50, MIN 51, MAX 52, CUSTOM 53, MOV 54, MOVC 55, MUL 56, NE 57, NOP 58, NOT 59, OR 60,
        RESINFO 61, RET 62, RETC 63, ROUND_NE 64, ROUND_NI 65, ROUND_PI 66, ROUND_Z 67, RSQ 68, SAMPLE 69, SAMPLE_C 70, SAMPLE_C_LZ 71,
        SAMPLE_L 72, SAMPLE_D 73, SAMPLE_B 74, SQRT 75, SWITCH 76, SINCOS 77, UDIV 78, ULT 79, UGE 80, UMUL 81, UMAD 82, UMAX 83, UMIN 84,
        USHR 85, UTOF 86, XOR 87, DCL_RESOURCE 88, DCL_CONSTANTS 89, DCL_SAMPLER 90, DCL_RANGE 91, DCL_GS_OUTPUT 92, DCL_GS_INPUT 93,
        DCL_MOST_VERTICES 94, DCL_INPUT 95, DCL_INPUT_SGV 96, DCL_INPUT_SIV 97, DCL_INPUT_PS 98, DCL_INPUT_PS_SGV 99, DCL_INPUT_PS_SIV 100,
        DCL_OUTPUT 101, DCL_OUTPUT_SGV 102, DCL_OUTPUT_SIV 103, DCL_TEMPS 104, DCL_ARRAY 105, DCL_FLAGS 106, LOD 108, GATHER 109,
        SAMPLE_POS 110, SAMPLE_INFO 111, EMIT_STREAM 117, CUT_STREAM 118, EMIT_CUT_STREAM 119, BUFINFO 121, DERIV_X_COARSE 122,
        DERIV_X_FINE 123, DERIV_Y_COARSE 124, DERIV_Y_FINE 125, GATHER_C 126, GATHER_PO 127, GATHER_PO_C 128, RCP 129, F32TOF16 130,
        F16TOF32 131, UADDC 132, USUBB 133, COUNTBITS 134, FIRSTBIT_HI 135, FIRSTBIT_LO 136, FIRSTBIT_SHI 137, UBFE 138, IBFE 139, BFI 140,
        BFREV 141, SWAPC 142, DCL_STREAM 143, DCL_GROUP 155, DCL_WRITTEN_TYPED 156, DCL_WRITTEN_RAW 157, DCL_WRITTEN_ROWS 158,
        DCL_SHARED_RAW 159, DCL_SHARED_ROWS 160, DCL_RESOURCE_RAW 161, DCL_RESOURCE_ROWS 162, LD_WRITTEN 163, STORE_WRITTEN 164,
        LD_RAW 165, STORE_RAW 166, LD_ROWS 167, STORE_ROWS 168, ATOMIC_AND 169, ATOMIC_OR 170, ATOMIC_XOR 171, ATOMIC_IADD 173,
        ATOMIC_IMAX 174, ATOMIC_IMIN 175, ATOMIC_UMAX 176, ATOMIC_UMIN 177, IMM_ATOMIC_IADD 180, IMM_ATOMIC_AND 181, IMM_ATOMIC_OR 182,
        IMM_ATOMIC_XOR 183, IMM_ATOMIC_EXCH 184, IMM_ATOMIC_CMP_EXCH 185, IMM_ATOMIC_IMAX 186, IMM_ATOMIC_IMIN 187, IMM_ATOMIC_UMAX 188,
        IMM_ATOMIC_UMIN 189, SYNC 190,
    }
}

/// Where in a row of registers: a number, and another register whose value is added
#[derive(Clone, Debug, Default)]
pub struct Index {
    pub at: u32,
    pub and: Option<Box<Operand>>,
}
#[derive(Clone, Debug, Default)]
pub struct Operand {
    pub kind: u32,
    /// Which of its four parts are meant: for something that is written, a bit each
    pub mask: u8,
    /// And for something that is read, one after the other
    pub swizzle: [u8; 4],
    pub negate: bool,
    pub absolute: bool,
    pub index: Vec<Index>,
    pub numbers: [u32; 4],
}
impl Operand {
    /// The number of a register that is named directly
    pub fn register(&self) -> u32 {
        self.index.first().map_or(0, |i| i.at)
    }
}
#[derive(Clone, Debug, Default)]
pub struct Instruction {
    pub op: u32,
    /// The first word, for what only some instructions have in it
    pub word: u32,
    pub operands: Vec<Operand>,
    /// How far from the place it looks
    pub offset: [i32; 3],
    /// What follows the operands of a declaration, or all of a table
    pub rest: Vec<u32>,
}
impl Instruction {
    pub fn saturates(&self) -> bool {
        self.word >> 13 & 1 != 0
    }
    /// Of `if`, `breakc` and the like: whether any bit must be set, or none
    pub fn if_set(&self) -> bool {
        self.word >> 18 & 1 != 0
    }
}

fn word(of: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(of.get(at..at.checked_add(4)?)?.try_into().unwrap()))
}
/// `size`: words of each. `first`: the word where the name stands
fn values(part: &[u8], size: usize, first: usize) -> Option<Vec<Value>> {
    let count = word(part, 0)? as usize;
    (0..count)
        .map(|i| {
            let at = |field: usize| word(part, 8 + (i * size + first + field) * 4);
            let name = part.get(at(0)? as usize..)?;
            let name = String::from_utf8_lossy(&name[..name.iter().position(|&c| c == 0)?]).into_owned();
            Some(Value { name, number: at(1)?, system: at(2)?, kind: at(3)?, register: at(4)?, mask: at(5)? as u8 & 15 })
        })
        .collect()
}

struct Words<'a>(&'a [u32]);
impl Words<'_> {
    fn next(&mut self) -> Option<u32> {
        let (&first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(first)
    }
    fn operand(&mut self) -> Option<Operand> {
        let token = self.next()?;
        let mut to = Operand { kind: token >> 12 & 0xFF, mask: 15, swizzle: [0, 1, 2, 3], ..Default::default() };
        let parts = token & 3;
        if parts == 2 {
            match token >> 2 & 3 {
                0 => {
                    to.mask = (token >> 4 & 15) as u8;
                }
                1 => to.swizzle = core::array::from_fn(|i| (token >> (4 + i * 2) & 3) as u8),
                _ => {
                    let one = (token >> 4 & 3) as u8;
                    (to.swizzle, to.mask) = ([one; 4], 1 << one);
                }
            }
        } else {
            (to.swizzle, to.mask) = ([0; 4], 1);
        }
        let mut more = token;
        while more >> 31 != 0 {
            more = self.next()?;
            if more & 63 == 1 {
                (to.negate, to.absolute) = (more >> 6 & 1 != 0, more >> 7 & 1 != 0);
            }
        }
        match to.kind {
            kind::NUMBERS if parts == 2 => {
                for n in &mut to.numbers {
                    *n = self.next()?;
                }
            }
            kind::NUMBERS => to.numbers = [self.next()?; 4],
            5 => return None, // of 64 bits
            _ => {}
        }
        for i in 0..token >> 20 & 3 {
            let (at, and) = match token >> (22 + i * 3) & 7 {
                0 => (self.next()?, None),
                2 => (0, Some(Box::new(self.operand()?))),
                3 => (self.next()?, Some(Box::new(self.operand()?))),
                _ => return None,
            };
            to.index.push(Index { at, and });
        }
        Some(to)
    }
}
fn instruction(words: &[u32]) -> Option<Instruction> {
    let mut left = Words(words);
    let first = left.next()?;
    let mut to = Instruction { op: first & 0x7FF, word: first, ..Default::default() };
    if to.op == op::CUSTOM {
        to.rest = words.get(2..)?.to_vec();
        return Some(to);
    }
    let mut more = first;
    while more >> 31 != 0 {
        more = left.next()?;
        if more & 63 == 1 {
            // Three numbers of four bits with a sign
            to.offset = [9, 13, 17].map(|at| ((more >> at & 15) as i32) << 28 >> 28);
        }
    }
    match to.op {
        op::DCL_TEMPS | op::DCL_ARRAY | op::DCL_FLAGS | op::DCL_GROUP | op::DCL_MOST_VERTICES | op::DCL_GS_INPUT | op::DCL_GS_OUTPUT | op::NOP => to.rest = left.0.to_vec(),
        88..=103 | 143 | 156..=162 => {
            to.operands.push(left.operand()?);
            to.rest = left.0.to_vec();
        }
        _ => {
            while !left.0.is_empty() {
                to.operands.push(left.operand()?);
            }
        }
    }
    Some(to)
}

impl Shader {
    /// None if this is not such code, or damaged
    pub fn read(code: &[u8]) -> Option<Self> {
        if !code.starts_with(b"DXBC") {
            return None;
        }
        let (mut inputs, mut outputs, mut words) = (vec![], vec![], vec![]);
        for i in 0..word(code, 28)? as usize {
            let at = word(code, 32 + i * 4)? as usize;
            let size = word(code, at + 4)? as usize;
            let part = code.get(at + 8..(at + 8).checked_add(size)?)?;
            match &code[at..at + 4] {
                b"ISGN" => inputs = values(part, 6, 0)?,
                b"ISG1" => inputs = values(part, 8, 1)?,
                b"OSGN" => outputs = values(part, 6, 0)?,
                b"OSG5" => outputs = values(part, 7, 1)?,
                b"OSG1" => outputs = values(part, 8, 1)?,
                b"SHEX" | b"SHDR" => words = part.chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect(),
                _ => {}
            }
        }
        let stage = match words.first()? >> 16 {
            0 => Stage::Pixel,
            1 => Stage::Vertex,
            2 => Stage::Geometry,
            3 => Stage::Hull,
            4 => Stage::Domain,
            5 => Stage::Compute,
            _ => return None,
        };
        let end = (*words.get(1)? as usize).min(words.len());
        let (mut at, mut code) = (2, vec![]);
        while at < end {
            let length = if words[at] & 0x7FF == op::CUSTOM { *words.get(at + 1)? } else { words[at] >> 24 & 0x7F } as usize;
            if length == 0 {
                return None;
            }
            code.push(instruction(words.get(at..at + length)?)?);
            at += length;
        }
        Some(Self { stage, inputs, outputs, code })
    }
}
