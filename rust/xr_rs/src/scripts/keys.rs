//! Keys and actions as scripts know them: `key_bindings`, `DIK_keys` and the functions that ask which key does what. From
//! `src/xrGame/key_binding_registrator_script.cpp`; the keys themselves are in [`crate::key_bindings`].

use super::bind::offer::{free, known, offer_to_all, Text};
use super::bind::whole::Whole;
use super::lua::State;
use crate::key_bindings::{xr_rs_keys_action_of, xr_rs_keys_number, Key, NAMES_FOR_SCRIPTS};
use core::ffi::{c_int, CStr};
use core::ptr::null;

/// `EGameActions`, in this order. The last one, `kEDITOR`, is not for scripts.
#[rustfmt::skip]
const ACTIONS: [&CStr; 95] = [
    c"kLEFT", c"kRIGHT", c"kUP", c"kDOWN", c"kJUMP", c"kCROUCH", c"kACCEL", c"kSPRINT_TOGGLE", c"kFWD", c"kBACK", c"kL_STRAFE",
    c"kR_STRAFE", c"kL_LOOKOUT", c"kR_LOOKOUT", c"kCAM_1", c"kCAM_2", c"kCAM_3", c"kCAM_ZOOM_IN", c"kCAM_ZOOM_OUT", c"kTORCH",
    c"kNIGHT_VISION", c"kDETECTOR", c"kWPN_1", c"kWPN_2", c"kWPN_3", c"kWPN_4", c"kWPN_5", c"kWPN_6", c"kARTEFACT", c"kWPN_NEXT",
    c"kWPN_FIRE", c"kWPN_ZOOM", c"kWPN_ZOOM_INC", c"kWPN_ZOOM_DEC", c"kWPN_RELOAD", c"kWPN_FUNC", c"kWPN_FIREMODE_PREV",
    c"kWPN_FIREMODE_NEXT", c"kPAUSE", c"kDROP", c"kUSE", c"kSCORES", c"kCHAT", c"kCHAT_TEAM", c"kSCREENSHOT", c"kQUIT", c"kCONSOLE",
    c"kINVENTORY", c"kBUY", c"kSKIN", c"kTEAM", c"kACTIVE_JOBS", c"kVOTE_BEGIN", c"kSHOW_ADMIN_MENU", c"kVOTE", c"kVOTEYES", c"kVOTENO",
    c"kNEXT_SLOT", c"kPREV_SLOT", c"kSPEECH_MENU_0", c"kSPEECH_MENU_1", c"kQUICK_USE_1", c"kQUICK_USE_2", c"kQUICK_USE_3", c"kQUICK_USE_4",
    c"kQUICK_SAVE", c"kQUICK_LOAD", c"kCUSTOM1", c"kCUSTOM2", c"kCUSTOM3", c"kCUSTOM4", c"kCUSTOM5", c"kCUSTOM6", c"kCUSTOM7", c"kCUSTOM8",
    c"kCUSTOM9", c"kCUSTOM10", c"kCUSTOM11", c"kCUSTOM12", c"kCUSTOM13", c"kCUSTOM14", c"kCUSTOM15", c"kCUSTOM16", c"kCUSTOM17",
    c"kCUSTOM18", c"kCUSTOM19", c"kCUSTOM20", c"kCUSTOM21", c"kCUSTOM22", c"kCUSTOM23", c"kCUSTOM24", c"kCUSTOM25", c"kSAFEMODE",
    c"kFREELOOK", c"kCAM_AUTOAIM",
];

struct Actions;
struct Keys;
known!(Actions Keys);

/// # Safety
/// The types are what C++ calls the two classes.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_keys(l: *mut State) {
    offer_to_all(
        l,
        &[
            (c"dik_to_keyname", free(|key: c_int, in_own_words: bool| Text(Key::numbered(key).map_or(null(), |key| key.place_of_name(in_own_words))))),
            (c"dik_to_bind", free(|key: c_int| f64::from(xr_rs_keys_action_of(key) as c_int))),
            (c"bind_to_dik", free(|action: c_int, which: c_int| f64::from(xr_rs_keys_number(action as u32, which)))),
            (c"key_state", free(|key: c_int| f64::from(u8::from(crate::input::owner::held(key))))),
        ],
    );
    let all: Vec<_> = ACTIONS.into_iter().zip(0..).collect();
    Whole::<Actions>::new(c"key_bindings").constants(&all).register(l, None);
    let all: Vec<_> = NAMES_FOR_SCRIPTS.iter().map(|(name, key)| (name.as_c_str(), *key)).collect();
    Whole::<Keys>::new(c"DIK_keys").constants(&all).register(l, None);
}
