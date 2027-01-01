//! Shaders of their machine code.

use super::objects::{Answer, Device1, Object};
use core::ptr::null_mut;

/// Direct3D 11.0 refuses a compute shader that writes to a buffer past the eighth. `needs`: what the compiler says that it needs
pub fn has_places_for(needs: u64) -> bool {
    const MANY_TO_WRITE_TO: u64 = 8; // D3D_SHADER_REQUIRES_64_UAVS
    needs & MANY_TO_WRITE_TO == 0
}

/// `kind`: the first letter of what it was compiled for
/// # Safety
/// The device is a living one, and the code is what the compiler made for this kind of shader.
pub unsafe fn make(device: Device1, kind: u8, code: &[u8], to: &mut Object) -> Answer {
    let (data, size, none) = (code.as_ptr().cast(), code.len(), null_mut());
    match kind {
        b'p' => device.CreatePixelShader(data, size, none, to),
        b'v' => device.CreateVertexShader(data, size, none, to),
        b'g' => device.CreateGeometryShader(data, size, none, to),
        b'h' => device.CreateHullShader(data, size, none, to),
        b'd' => device.CreateDomainShader(data, size, none, to),
        _ => device.CreateComputeShader(data, size, none, to),
    }
}
