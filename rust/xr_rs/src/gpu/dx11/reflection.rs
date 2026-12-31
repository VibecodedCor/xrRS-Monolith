//! What Direct3D's compiler tells about a finished shader: its buffers of constants, their members, and the pictures,
//! samplers and buffers it reads.
//!
//! Only the shader as a whole is an object with a count of its users. The parts belong to it and have no functions but
//! their own. `oracle/gpu` compares numbers, arguments and answers with the C header of mingw-w64.

#![allow(non_snake_case)]

use super::context::Object;
use super::objects::{function, Answer};
use core::ffi::{c_char, c_void};
use core::ptr::null;

/// The number comes first, then the function as in the header.
macro_rules! parts {
    ($($(#[$doc:meta])* $part:ident { $($number:literal $name:ident($($arg:ident: $kind:ty),*) -> $answer:ty;)* })*) => {$(
        $(#[$doc])*
        #[repr(transparent)]
        #[derive(Clone, Copy)]
        pub struct $part(pub Object);

        impl $part {
            pub fn is_none(self) -> bool {
                self.0.is_null()
            }
            $(
                /// # Safety
                /// It must be a living one of this kind.
                pub unsafe fn $name(self, $($arg: $kind),*) -> $answer {
                    let call: unsafe extern "system" fn(Object, $($kind),*) -> $answer = core::mem::transmute(function(self.0, $number));
                    call(self.0, $($arg),*)
                }
            )*
        }
    )*};
}

#[rustfmt::skip]
parts! {
    /// `ID3D11ShaderReflection`
    Reflection {
        2 Release() -> u32;
        3 GetDesc(to: *mut ShaderDesc) -> Answer;
        4 GetConstantBufferByIndex(index: u32) -> Buffer;
        6 GetResourceBindingDesc(index: u32, to: *mut ResourceDesc) -> Answer;
        8 GetOutputParameterDesc(index: u32, to: *mut ParameterDesc) -> Answer;
        21 GetRequiresFlags() -> u64;
    }
    /// `ID3D11ShaderReflectionConstantBuffer`
    Buffer {
        0 GetDesc(to: *mut BufferDesc) -> Answer;
        1 GetVariableByIndex(index: u32) -> Variable;
    }
    /// `ID3D11ShaderReflectionVariable`
    Variable {
        0 GetDesc(to: *mut VariableDesc) -> Answer;
        1 GetType() -> Type;
    }
    /// `ID3D11ShaderReflectionType`
    Type {
        0 GetDesc(to: *mut TypeDesc) -> Answer;
    }
}

/// `D3D11_SHADER_DESC`. What is not used here has no name.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ShaderDesc {
    pub version: u32,
    pub creator: *const c_char,
    pub flags: u32,
    pub buffers: u32,
    pub resources: u32,
    pub others: [u32; 33],
}
/// `D3D11_SHADER_BUFFER_DESC`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct BufferDesc {
    pub name: *const c_char,
    pub kind: u32,
    pub variables: u32,
    pub size: u32,
    pub flags: u32,
}
/// `D3D11_SHADER_VARIABLE_DESC`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VariableDesc {
    pub name: *const c_char,
    pub start: u32,
    pub size: u32,
    pub flags: u32,
    pub default: *const c_void,
    pub others: [u32; 4],
}
/// `D3D11_SHADER_TYPE_DESC`
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TypeDesc {
    pub class: u32,
    pub kind: u32,
    pub rows: u32,
    pub columns: u32,
    pub elements: u32,
    pub members: u32,
    pub offset: u32,
    pub name: *const c_char,
}
/// `D3D11_SHADER_INPUT_BIND_DESC`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ResourceDesc {
    pub name: *const c_char,
    pub kind: u32,
    pub place: u32,
    pub count: u32,
    pub flags: u32,
    pub return_type: u32,
    pub dimension: u32,
    pub samples: u32,
}
/// `D3D11_SIGNATURE_PARAMETER_DESC`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ParameterDesc {
    pub name: *const c_char,
    pub index: u32,
    pub register: u32,
    pub value: u32,
    pub kind: u32,
    pub mask: u8,
    pub read_write: u8,
    pub stream: u32,
    pub precision: u32,
}

impl ShaderDesc {
    pub const EMPTY: Self = Self { version: 0, creator: null(), flags: 0, buffers: 0, resources: 0, others: [0; 33] };
}
impl BufferDesc {
    pub const EMPTY: Self = Self { name: null(), kind: 0, variables: 0, size: 0, flags: 0 };
}
impl VariableDesc {
    pub const EMPTY: Self = Self { name: null(), start: 0, size: 0, flags: 0, default: null(), others: [0; 4] };
}
impl TypeDesc {
    pub const EMPTY: Self = Self { class: 0, kind: 0, rows: 0, columns: 0, elements: 0, members: 0, offset: 0, name: null() };
}
impl ResourceDesc {
    pub const EMPTY: Self = Self { name: null(), kind: 0, place: 0, count: 0, flags: 0, return_type: 0, dimension: 0, samples: 0 };
}
impl ParameterDesc {
    pub const EMPTY: Self = Self { name: null(), index: 0, register: 0, value: 0, kind: 0, mask: 0, read_write: 0, stream: 0, precision: 0 };
}
const _: () = assert!(size_of::<ShaderDesc>() == 160 && size_of::<BufferDesc>() == 24 && size_of::<VariableDesc>() == 48);
const _: () = assert!(size_of::<TypeDesc>() == 40 && size_of::<ResourceDesc>() == 40 && size_of::<ParameterDesc>() == 40);
