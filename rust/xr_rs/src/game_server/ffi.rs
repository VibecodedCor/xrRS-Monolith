//! The C interface, declared for C++ in `src/xrGame/xr_rs_server.h`

use super::*;

#[no_mangle]
pub extern "C" fn xr_rs_server_is_there() -> bool {
    now().is_some()
}

/// Of the level. It does nothing if there is no server any more.
#[no_mangle]
pub extern "C-unwind" fn xr_rs_server_message(p: &mut NetPacket) {
    super::send(p)
}
