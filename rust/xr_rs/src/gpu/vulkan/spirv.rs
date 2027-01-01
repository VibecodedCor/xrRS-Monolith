//! Writes SPIR-V: numbers for things, types and constants that are there only once, and the parts of a module in their order.
//! Names and numbers are those of the specification.

use std::collections::HashMap;

pub type Id = u32;

#[rustfmt::skip]
pub mod o {
    macro_rules! ops { ($($name:ident $number:literal,)*) => { $(pub const $name: u32 = $number;)* } }
    ops! {
        EXT_INST 12, MEMORY_MODEL 14, ENTRY_POINT 15, EXECUTION_MODE 16, CAPABILITY 17, TYPE_VOID 19, TYPE_BOOL 20, TYPE_INT 21,
        TYPE_FLOAT 22, TYPE_VECTOR 23, TYPE_IMAGE 25, TYPE_SAMPLER 26, TYPE_SAMPLED_IMAGE 27, TYPE_ARRAY 28, TYPE_RUNTIME_ARRAY 29,
        TYPE_STRUCT 30, TYPE_POINTER 32, TYPE_FUNCTION 33, CONSTANT 43, CONSTANT_COMPOSITE 44, CONSTANT_NULL 46, FUNCTION 54, FUNCTION_END 56,
        VARIABLE 59, LOAD 61, STORE 62, ACCESS_CHAIN 65, DECORATE 71, MEMBER_DECORATE 72, VECTOR_SHUFFLE 79, COMPOSITE_CONSTRUCT 80,
        COMPOSITE_EXTRACT 81, SAMPLED_IMAGE 86, SAMPLE 87, SAMPLE_LOD 88, SAMPLE_DREF 89, SAMPLE_DREF_LOD 90, FETCH 95, GATHER 96,
        DREF_GATHER 97, IMAGE_READ 98, IMAGE_WRITE 99, QUERY_SIZE_LOD 103, QUERY_SIZE 104, QUERY_LOD 105, QUERY_LEVELS 106, QUERY_SAMPLES 107,
        F_TO_U 109, F_TO_S 110, S_TO_F 111, U_TO_F 112, U_TO_POINTER 120, BITCAST 124, S_NEGATE 126, F_NEGATE 127, I_ADD 128, F_ADD 129, I_SUB 130,
        I_MUL 132, F_MUL 133, U_DIV 134, F_DIV 136, U_MOD 137, VECTOR_TIMES_SCALAR 142, DOT 148, I_ADD_CARRY 149, I_SUB_BORROW 150, U_MUL_EXTENDED 151, S_MUL_EXTENDED 152, ANY 154, ALL 155, LOGICAL_AND 167,
        SELECT 169, I_EQUAL 170, I_NOT_EQUAL 171, U_GREATER_EQUAL 174, S_GREATER_EQUAL 175, U_LESS 176, S_LESS 177, F_EQUAL 180,
        F_NOT_EQUAL 183, F_LESS 184, F_GREATER_EQUAL 190, SHIFT_RIGHT_U 194, SHIFT_RIGHT_S 195, SHIFT_LEFT 196, OR 197, XOR 198, AND 199, NOT 200,
        BIT_INSERT 201, BIT_EXTRACT_S 202, BIT_EXTRACT_U 203, BIT_REVERSE 204, BIT_COUNT 205, DPDX 207, DPDY 208, DPDX_FINE 210, DPDY_FINE 211,
        DPDX_COARSE 213, DPDY_COARSE 214, EMIT_VERTEX 218, END_PRIMITIVE 219, CONTROL_BARRIER 224, MEMORY_BARRIER 225, ATOMIC_EXCHANGE 229,
        ATOMIC_COMPARE_EXCHANGE 230, ATOMIC_I_ADD 234, ATOMIC_S_MIN 236, ATOMIC_U_MIN 237, ATOMIC_S_MAX 238, ATOMIC_U_MAX 239, ATOMIC_AND 240,
        ATOMIC_OR 241, ATOMIC_XOR 242, IMAGE_TEXEL_POINTER 60, LOOP_MERGE 246, SELECTION_MERGE 247, LABEL 248, BRANCH 249, BRANCH_IF 250,
        SWITCH 251, RETURN 253, UNREACHABLE 255, DEMOTE 5380,
    }
}
/// Functions of `GLSL.std.450`
#[rustfmt::skip]
pub mod glsl {
    macro_rules! ops { ($($name:ident $number:literal,)*) => { $(pub const $name: u32 = $number;)* } }
    ops! {
        ROUND_EVEN 2, TRUNC 3, F_ABS 4, FLOOR 8, CEIL 9, FRACT 10, SIN 13, COS 14, EXP2 29, LOG2 30, SQRT 31, INVERSE_SQRT 32, U_MIN 38,
        S_MIN 39, U_MAX 41, S_MAX 42, PACK_HALF 58, UNPACK_HALF 62, FIND_LSB 73, FIND_S_MSB 74, FIND_U_MSB 75, N_MIN 79, N_MAX 80, N_CLAMP 81,
    }
}
/// Where a variable lies
pub mod class {
    pub const UNIFORM_CONSTANT: u32 = 0;
    pub const INPUT: u32 = 1;
    pub const UNIFORM: u32 = 2;
    pub const OUTPUT: u32 = 3;
    pub const WORKGROUP: u32 = 4;
    pub const PRIVATE: u32 = 6;
    pub const PUSH: u32 = 9;
    pub const IMAGE: u32 = 11;
    pub const PHYSICAL: u32 = 5349;
}
pub mod deco {
    pub const BLOCK: u32 = 2;
    pub const ARRAY_STRIDE: u32 = 6;
    pub const BUILT_IN: u32 = 11;
    pub const NO_PERSPECTIVE: u32 = 13;
    pub const FLAT: u32 = 14;
    pub const CENTROID: u32 = 16;
    pub const SAMPLE: u32 = 17;
    pub const INVARIANT: u32 = 18;
    pub const NON_WRITABLE: u32 = 24;
    pub const LOCATION: u32 = 30;
    pub const BINDING: u32 = 33;
    pub const SET: u32 = 34;
    pub const OFFSET: u32 = 35;
    pub const NO_CONTRACTION: u32 = 42;
}

/// A type of numbers that registers can be read as
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Num {
    F,
    U,
    S,
}

#[derive(Default)]
pub struct Module {
    next: Id,
    capabilities: Vec<u32>,
    pub modes: Vec<u32>,
    decorations: Vec<u32>,
    /// Types, constants and variables
    globals: Vec<u32>,
    pub body: Vec<u32>,
    /// What the entry point names
    interface: Vec<Id>,
    known: HashMap<Vec<u32>, Id>,
    glsl: Id,
    pub main: Id,
}
fn put(to: &mut Vec<u32>, op: u32, words: &[u32]) {
    to.push((words.len() as u32 + 1) << 16 | op);
    to.extend(words);
}
fn text(what: &str) -> Vec<u32> {
    let mut bytes = what.as_bytes().to_vec();
    bytes.resize(bytes.len() / 4 * 4 + 4, 0);
    bytes.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect()
}
impl Module {
    pub fn new() -> Self {
        let mut new = Self { next: 1, ..Default::default() };
        (new.glsl, new.main) = (new.id(), new.id());
        new
    }
    pub fn id(&mut self) -> Id {
        self.next += 1;
        self.next - 1
    }
    pub fn capability(&mut self, number: u32) {
        if !self.capabilities.contains(&number) {
            self.capabilities.push(number);
        }
    }
    pub fn decorate(&mut self, id: Id, what: &[u32]) {
        let words: Vec<u32> = [&[id], what].concat();
        put(&mut self.decorations, o::DECORATE, &words);
    }
    pub fn decorate_member(&mut self, id: Id, member: u32, what: &[u32]) {
        let words: Vec<u32> = [&[id, member], what].concat();
        put(&mut self.decorations, o::MEMBER_DECORATE, &words);
    }
    pub fn mode(&mut self, words: &[u32]) {
        let words = [&[self.main], words].concat();
        put(&mut self.modes, o::EXECUTION_MODE, &words);
    }

    // ---- types and constants ----

    /// One of each. `decorated`: what makes it another one though its words are the same
    fn type_of(&mut self, op: u32, words: &[u32], decorated: &[u32]) -> Id {
        let key = [&[op], words, &[u32::MAX], decorated].concat();
        if let Some(&id) = self.known.get(&key) {
            return id;
        }
        let id = self.id();
        put(&mut self.globals, op, &[&[id], words].concat());
        if !decorated.is_empty() {
            self.decorate(id, decorated);
        }
        self.known.insert(key, id);
        id
    }
    pub fn void(&mut self) -> Id {
        self.type_of(o::TYPE_VOID, &[], &[])
    }
    pub fn bool(&mut self, count: usize) -> Id {
        let one = self.type_of(o::TYPE_BOOL, &[], &[]);
        self.row(one, count)
    }
    fn row(&mut self, one: Id, count: usize) -> Id {
        if count == 1 { one } else { self.type_of(o::TYPE_VECTOR, &[one, count as u32], &[]) }
    }
    pub fn num(&mut self, kind: Num, count: usize) -> Id {
        let one = match kind {
            Num::F => self.type_of(o::TYPE_FLOAT, &[32], &[]),
            Num::U => self.type_of(o::TYPE_INT, &[32, 0], &[]),
            Num::S => self.type_of(o::TYPE_INT, &[32, 1], &[]),
        };
        self.row(one, count)
    }
    /// Two numbers of this type together
    pub fn pair(&mut self, of: Id) -> Id {
        self.type_of(o::TYPE_STRUCT, &[of, of], &[])
    }
    pub fn pointer(&mut self, class: u32, to: Id) -> Id {
        self.type_of(o::TYPE_POINTER, &[class, to], &[])
    }
    /// `stride`: bytes from one to the next, where others see how it lies. 0: nobody does
    pub fn array(&mut self, of: Id, count: u32, stride: u32) -> Id {
        let count = self.constant(Num::U, count);
        self.type_of(o::TYPE_ARRAY, &[of, count], &[deco::ARRAY_STRIDE, stride][..if stride == 0 { 0 } else { 2 }])
    }
    pub fn endless(&mut self, of: Id, stride: u32) -> Id {
        self.type_of(o::TYPE_RUNTIME_ARRAY, &[of], &[deco::ARRAY_STRIDE, stride][..if stride == 0 { 0 } else { 2 }])
    }
    /// A block with one thing in it
    pub fn block(&mut self, of: Id) -> Id {
        let key = vec![o::TYPE_STRUCT, of, deco::BLOCK];
        if let Some(&id) = self.known.get(&key) {
            return id;
        }
        let id = self.id();
        put(&mut self.globals, o::TYPE_STRUCT, &[id, of]);
        self.decorate(id, &[deco::BLOCK]);
        self.decorate_member(id, 0, &[deco::OFFSET, 0]);
        self.known.insert(key, id);
        id
    }
    /// Dimension, whether it is for comparing, an array, of several samples, and 1 if sampled or 2 if written, and its format
    pub fn image(&mut self, kind: Num, words: [u32; 6]) -> Id {
        let of = self.num(kind, 1);
        self.type_of(o::TYPE_IMAGE, &[&[of], &words[..]].concat(), &[])
    }
    pub fn sampler(&mut self) -> Id {
        self.type_of(o::TYPE_SAMPLER, &[], &[])
    }
    pub fn sampled(&mut self, image: Id) -> Id {
        self.type_of(o::TYPE_SAMPLED_IMAGE, &[image], &[])
    }
    fn constant_of(&mut self, op: u32, ty: Id, words: &[u32]) -> Id {
        let key = [&[op, ty], words].concat();
        if let Some(&id) = self.known.get(&key) {
            return id;
        }
        let id = self.id();
        put(&mut self.globals, op, &[&[ty, id], words].concat());
        self.known.insert(key, id);
        id
    }
    pub fn constant(&mut self, kind: Num, bits: u32) -> Id {
        let ty = self.num(kind, 1);
        self.constant_of(o::CONSTANT, ty, &[bits])
    }
    pub fn constants(&mut self, kind: Num, bits: &[u32]) -> Id {
        let all: Vec<Id> = bits.iter().map(|b| self.constant(kind, *b)).collect();
        if let [one] = all[..] {
            return one;
        }
        let ty = self.num(kind, all.len());
        self.constant_of(o::CONSTANT_COMPOSITE, ty, &all)
    }
    pub fn composite(&mut self, ty: Id, parts: &[Id]) -> Id {
        self.constant_of(o::CONSTANT_COMPOSITE, ty, parts)
    }
    pub fn null(&mut self, ty: Id) -> Id {
        self.constant_of(o::CONSTANT_NULL, ty, &[])
    }
    /// A variable for all of the module. `first`: what is in it at the begin
    pub fn variable(&mut self, class: u32, ty: Id, first: Option<Id>) -> Id {
        let pointer = self.pointer(class, ty);
        let id = self.id();
        let words = [&[pointer, id, class], first.as_slice()].concat();
        put(&mut self.globals, o::VARIABLE, &words);
        self.interface.push(id); // all of them, since SPIR-V 1.4
        id
    }

    // ---- what it does ----

    pub fn put(&mut self, op: u32, words: &[u32]) {
        put(&mut self.body, op, words);
    }
    /// Something with a result
    pub fn get(&mut self, op: u32, ty: Id, words: &[u32]) -> Id {
        let id = self.id();
        put(&mut self.body, op, &[&[ty, id], words].concat());
        id
    }
    pub fn function(&mut self, number: u32, ty: Id, words: &[u32]) -> Id {
        let set = self.glsl;
        self.get(o::EXT_INST, ty, &[&[set, number], words].concat())
    }
    pub fn label(&mut self, id: Id) {
        self.put(o::LABEL, &[id]);
    }

    /// `model`: which kind of shader
    pub fn finish(mut self, model: u32) -> Vec<u32> {
        let (void, main) = (self.void(), self.main);
        let kind = self.type_of(o::TYPE_FUNCTION, &[void], &[]);
        let begin = self.id();
        let physical = self.capabilities.contains(&5347);
        // Version 1.6, which every Vulkan since 1.3 takes
        let mut to = vec![0x0723_0203, 0x0001_0600, 0, self.next, 0];
        self.capabilities.iter().for_each(|c| put(&mut to, o::CAPABILITY, &[*c]));
        put(&mut to, 11, &[&[self.glsl][..], &text("GLSL.std.450")].concat());
        put(&mut to, o::MEMORY_MODEL, &[if physical { 5348 } else { 0 }, 1]);
        put(&mut to, o::ENTRY_POINT, &[&[model, main][..], &text("main"), &self.interface].concat());
        to.extend(&self.modes);
        to.extend(&self.decorations);
        to.extend(&self.globals);
        put(&mut to, o::FUNCTION, &[void, main, 0, kind]);
        put(&mut to, o::LABEL, &[begin]);
        to.extend(&self.body);
        put(&mut to, o::FUNCTION_END, &[]);
        to
    }
}
