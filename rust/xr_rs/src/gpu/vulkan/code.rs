//! A shader: Microsoft's machine code as it was read, and what [`translate`](super::translate) made of it for the others it is drawn with.

use super::dxbc::{Shader, Stage};
use super::gpu::gpu;
use super::translate::{puts_out, translate, With, Word};
use ash::vk;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

pub struct Code {
    /// None: nobody can read it
    shader: Option<Shader>,
    /// Registers for the next shader, or the targets that it writes, a bit each
    pub puts_out: u32,
    /// Registers that it reads, a bit each
    pub wants: u32,
    made: Mutex<HashMap<With, Option<Arc<Made>>>>,
}
/// For the graphics card
pub struct Made {
    pub module: vk::ShaderModule,
    pub words: Vec<Word>,
    /// Which numbers it reads, a bit each
    pub numbers: u32,
}
impl Drop for Made {
    fn drop(&mut self) {
        // SAFETY: pipelines do not need it once they are made.
        unsafe { gpu().device.destroy_shader_module(self.module, None) }
    }
}
/// One thing that goes in
pub struct Input<'a> {
    pub name: &'a str,
    pub number: u32,
    pub register: u32,
}
impl Code {
    pub fn new(bytes: &[u8]) -> Self {
        let shader = Shader::read(bytes);
        let wants = shader.iter().flat_map(|s| &s.inputs).fold(0, |all, v| all | 1 << (v.register & 31));
        Self { puts_out: shader.as_ref().map_or(0, puts_out), wants, shader, made: Mutex::default() }
    }
    /// Of a shader for vertices, what each of them has to have
    pub fn inputs(&self) -> impl Iterator<Item = Input<'_>> {
        self.shader.iter().filter(|s| s.stage == Stage::Vertex).flat_map(|s| &s.inputs).filter(|v| v.system == 0).map(|v| Input { name: &v.name, number: v.number, register: v.register })
    }
    /// None if it can't be translated, and the log says so once.
    pub unsafe fn make(&self, with: With) -> Option<Arc<Made>> {
        let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        let make = || {
            let new = self.shader.as_ref().ok_or("it can't be read".to_string()).and_then(|s| translate(s, with));
            let new = new.and_then(|t| {
                let module = gpu().device.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&t.code), None).map_err(|e| format!("{e:?}"))?;
                Ok(Arc::new(Made { module, words: t.words, numbers: t.numbers }))
            });
            new.inspect_err(|why| super::pipelines::refused(&format!("a shader: {why}"))).ok()
        };
        made.entry(with).or_insert_with(make).clone()
    }
}
