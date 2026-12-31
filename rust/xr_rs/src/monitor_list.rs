//! The monitors that the options offer, by the names their owner knows them by. Port of
//! `src/xrEngine/MonitorList.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::engine_cpp::say;
use crate::windows_api::*;
use core::ffi::{c_char, CStr};
use core::ptr::{null, null_mut};
use std::collections::BTreeMap;
use std::ffi::CString;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// `xr_token`: a value that a console command offers
#[repr(C)]
pub struct Token {
    pub name: *const c_char,
    pub id: i32,
}

/// The monitor behind an output of the graphics card, as Windows knows it
#[derive(Clone, Debug, Default, PartialEq)]
pub struct About {
    /// Empty if Windows has none
    pub name: Vec<u8>,
    pub connector: u32,
    pub connector_number: u32,
}

/// What each output is called in the options: the monitor's name, or that of the output. Several with the
/// same name get their connector added.
pub fn labels(outputs: &[Vec<u8>], known: &BTreeMap<Vec<u8>, About>) -> Vec<Vec<u8>> {
    let about = |output| known.get(output).filter(|about| !about.name.is_empty());
    let names: Vec<&[u8]> = outputs.iter().map(|output| about(output).map_or(&output[..], |about| &about.name)).collect();
    let several = |name: &[u8]| names.iter().filter(|&&n| n == name).count() > 1;
    let label = |(output, &name): (&Vec<u8>, &&[u8])| {
        let mut label = name.to_vec();
        if let Some(about) = known.get(output).filter(|_| several(name)) {
            label.extend(format!(" ({}-{})", connector_name(about.connector), about.connector_number.wrapping_add(1)).bytes());
        }
        label
    };
    outputs.iter().zip(&names).map(label).collect()
}

/// `DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY`
fn connector_name(connector: u32) -> &'static str {
    match connector {
        0 => "VGA",
        4 => "DVI",
        5 => "HDMI",
        10 | 11 => "DP",
        0x8000_0000 => "INT",
        _ => "OUT",
    }
}

// ---- Windows ----

const ACTIVE_ONLY: u32 = 2;
const SOURCE_NAME: u32 = 1;
const TARGET_NAME: u32 = 2;
const TEXT: u32 = 0x12;
/// `DEVPKEY_Device_InstanceId`, `DEVPKEY_Device_DeviceDesc`
const INSTANCE: PropertyKey = PropertyKey { group: Guid(0x78c34fc8, 0x104a, 0x4aca, [0x9e, 0xa4, 0x52, 0x4d, 0x52, 0x99, 0x6e, 0x57]), number: 256 };
const DESCRIPTION: PropertyKey = PropertyKey { group: Guid(0xa45c254e, 0xdf1c, 0x4efd, [0x80, 0x20, 0x67, 0xd1, 0x46, 0xa8, 0x50, 0xe0]), number: 2 };

/// In the page of this computer. `N`: the C++ had room for so many bytes with the zero, and one more stays free.
fn in_page<const N: usize>(text: &[u16]) -> Vec<u8> {
    let mut to = [0u8; N];
    unsafe { WideCharToMultiByte(0, 0, text.as_ptr(), -1, to.as_mut_ptr(), N as i32 - 1, null(), null_mut()) };
    until_zero(&to)
}

fn until_zero(text: &[u8]) -> Vec<u8> {
    text.split(|&c| c == 0).next().unwrap_or(text).to_vec()
}

/// What the device manager calls the monitor. Screens of laptops often have no other name.
fn description(path: &[u16; 128]) -> Option<Vec<u8>> {
    if path[0] == 0 {
        return None;
    }
    let (mut instance, mut text, mut node) = ([0u16; 512], [0u16; 256], 0);
    let property = |answer, kind| (answer == 0 && kind == TEXT).then_some(());
    unsafe {
        let (mut size, mut kind) = (1024, 0);
        property(CM_Get_Device_Interface_PropertyW(path.as_ptr(), &INSTANCE, &mut kind, instance.as_mut_ptr().cast(), &mut size, 0), kind)?;
        if CM_Locate_DevNodeW(&mut node, instance.as_ptr(), 0) != 0 {
            return None;
        }
        (size, kind) = (512, 0);
        property(CM_Get_DevNode_PropertyW(node, &DESCRIPTION, &mut kind, text.as_mut_ptr().cast(), &mut size, 0), kind)?;
    }
    (text[0] != 0).then(|| in_page::<128>(&text))
}

/// The monitors by the names of their outputs
fn known_monitors() -> BTreeMap<Vec<u8>, About> {
    let mut known = BTreeMap::new();
    let (mut path_count, mut mode_count) = (0, 0);
    if unsafe { GetDisplayConfigBufferSizes(ACTIVE_ONLY, &mut path_count, &mut mode_count) } != 0 || path_count == 0 {
        return known;
    }
    let mut paths = vec![DisplayPath::default(); path_count as usize];
    let mut modes = vec![DisplayPathMode::default(); mode_count as usize];
    if unsafe { QueryDisplayConfig(ACTIVE_ONLY, &mut path_count, paths.as_mut_ptr(), &mut mode_count, modes.as_mut_ptr(), null_mut()) } != 0 {
        return known;
    }
    for path in paths.iter().take(path_count as usize) {
        let question = |what, size, adapter, id| DisplayQuestion { what, size: size as u32, adapter, id };
        let mut source = DisplaySourceName { question: question(SOURCE_NAME, size_of::<DisplaySourceName>(), path.source_adapter, path.source), name: [0; 32] };
        if unsafe { DisplayConfigGetDeviceInfo((&raw mut source).cast()) } != 0 {
            continue;
        }
        let mut target = DisplayTargetName {
            question: question(TARGET_NAME, size_of::<DisplayTargetName>(), path.target_adapter, path.target),
            flags: 0,
            connector: 0,
            maker: 0,
            product: 0,
            connector_number: 0,
            name: [0; 64],
            path: [0; 128],
        };
        if unsafe { DisplayConfigGetDeviceInfo((&raw mut target).cast()) } != 0 {
            continue;
        }
        let name = if target.name[0] != 0 { in_page::<128>(&target.name) } else { description(&target.path).unwrap_or_default() };
        known.insert(in_page::<64>(&source.name), About { name, connector: target.connector, connector_number: target.connector_number });
    }
    known
}

/// The outputs in the order of Windows, and whether it has gone over all of them
fn outputs() -> (Vec<(Vec<u8>, Handle)>, bool) {
    unsafe extern "system-unwind" fn each(monitor: Handle, _: Handle, _: *mut Rect, to: isize) -> i32 {
        let mut about = NamedMonitorInfo::default();
        about.info.size = size_of::<NamedMonitorInfo>() as u32;
        if unsafe { GetMonitorInfoA(monitor, (&raw mut about).cast()) } != 0 {
            unsafe { &mut *(to as *mut Vec<(Vec<u8>, Handle)>) }.push((until_zero(&about.name), monitor));
        }
        1
    }
    let mut outputs = vec![];
    let done = unsafe { EnumDisplayMonitors(null_mut(), null(), each, &raw mut outputs as isize) } != 0;
    (outputs, done)
}

// ---- the list of the game ----

/// The list as the console reads it: "Auto", the monitors, an end without a name
struct Monitors {
    tokens: Vec<Token>,
    names: Vec<CString>,
    handles: Vec<Handle>,
}
// SAFETY: the tokens point to its names, and the handles are numbers for Windows.
unsafe impl Send for Monitors {}

static MONITORS: Mutex<Option<Monitors>> = Mutex::new(None);
/// The one that the player wants. "Auto" or none: where the mouse is
static CHOSEN: Mutex<Option<CString>> = Mutex::new(None);

fn monitors() -> MutexGuard<'static, Option<Monitors>> {
    MONITORS.lock().unwrap_or_else(PoisonError::into_inner)
}
fn chosen() -> MutexGuard<'static, Option<CString>> {
    CHOSEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Asks Windows which there are, unless that was done.
pub fn fill() {
    if monitors().is_some() {
        return;
    }
    let known = known_monitors();
    let (outputs, done) = outputs();
    let count = outputs.len();
    let (outputs, handles): (Vec<_>, Vec<_>) = outputs.into_iter().unzip();
    let names = [b"Auto".to_vec()].into_iter().chain(labels(&outputs, &known));
    let names: Vec<_> = names.map(|name| CString::new(name).unwrap_or_default()).collect();
    let ends = Token { name: null(), id: -1 };
    let tokens = names.iter().zip(0..).map(|(name, id)| Token { name: name.as_ptr(), id }).chain([ends]).collect();
    *monitors() = Some(Monitors { tokens, names, handles });
    if !done || count == 0 {
        say("! vid_monitor: EnumDisplayMonitors returned no monitors, list will be Auto-only");
    }
    say(format!("* vid_monitor: enumerated {count} monitor(s)"));
}
pub fn forget() {
    *monitors() = None;
}
/// Others are there.
pub fn refresh() {
    say("* vid_monitor: live-refresh triggered");
    forget();
    fill();
}

pub fn choose(name: &CStr) {
    *chosen() = Some(name.into());
}
/// Null: any
pub fn wanted() -> Handle {
    let Some(name) = chosen().clone().filter(|name| !name.is_empty() && name.as_c_str() != c"Auto") else { return null_mut() };
    let found = {
        let all = monitors();
        let Some(all) = &*all else { return null_mut() };
        all.names.iter().skip(1).position(|n| *n == name).map(|i| all.handles[i])
    };
    found.unwrap_or_else(|| {
        say([b"! vid_monitor: '", name.as_bytes(), b"' not found on this system, using Auto"].concat());
        null_mut()
    })
}


/// Nobody writes into them. They stay until other monitors are there. Null: not asked yet
pub fn tokens() -> *const Token {
    monitors().as_ref().map_or(null(), |all| all.tokens.as_ptr())
}
/// Good until another one is chosen
pub fn chosen_name() -> *const c_char {
    chosen().as_ref().map_or(c"Auto".as_ptr(), |name| name.as_ptr())
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_monitors() {
        let about = |name: &str, connector, connector_number| About { name: name.into(), connector, connector_number };
        let known: BTreeMap<Vec<u8>, About> = [
            (b"1".to_vec(), about("DELL", 10, 0)),
            (b"2".to_vec(), about("DELL", 5, 1)),
            (b"3".to_vec(), about("", 0, 0)),
            (b"4".to_vec(), about("LG", 5, 0)),
        ].into();
        let outputs = [b"1".to_vec(), b"2".to_vec(), b"3".to_vec(), b"4".to_vec(), b"5".to_vec()];
        let expected: [&[u8]; 5] = [b"DELL (DP-1)", b"DELL (HDMI-2)", b"3", b"LG", b"5"];
        assert_eq!(labels(&outputs, &known), expected);
    }
}
