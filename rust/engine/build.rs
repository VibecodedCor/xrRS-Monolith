//! What the linker is told: the foreign libraries, the kind of program, and its icon, picture and version (resource.rc).
//!
//! The libraries that are built from their sources (imgui with implot, LuaJIT, lua_extensions, OpenAL) come from the solution of Visual
//! Studio, which puts them into `_build/_game/bin_dbg/x64/Release`. `XR_FOREIGN` names another folder.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

const FOLDERS: [&str; 3] = [
    "sdk/libraries/x64",
    "src/3rd party/FidelityFX-SDK-release-FSR3/FidelityFX/lib",
    "src/3rd party/streamline-sdk-v2.11.1/lib/x64",
];

const LIBRARIES: [&str; 21] = [
    // built from their sources
    "imgui", "lua51", "lua_extensions", "OpenAL32",
    // ready-made
    "sl.interposer", "ffx_fsr3_x64", "ffx_fsr3upscaler_x64", "ffx_opticalflow_x64", "ffx_frameinterpolation_x64",
    "discord_game_sdk",
    // Windows
    "dxgi", "D3DCompiler", "dinput8", "dxguid", "winmm", "vfw32", "cfgmgr32", "shell32", "ole32", "dbghelp", "advapi32",
];

/// Only for AnomalyDX11.exe. What AnomalyDX12.exe wants of Direct3D 12 the crate `windows` names by itself, and AnomalyVulkan.exe
/// loads Vulkan when it starts.
const DX11: [&str; 3] = ["ffx_backend_dx11_x64", "d3dx11", "d3d11"];
/// AnomalyDX12.exe and AnomalyVulkan.exe have no DLSS yet. Its library would stand between the game and DXGI, so it is loaded only if it is ever called.
const NO_DLSS: [&str; 2] = ["delayimp.lib", "/DELAYLOAD:sl.interposer.dll"];

const OPTIONS: [&str; 7] = [
    "/SUBSYSTEM:WINDOWS",
    "/LARGEADDRESSAWARE",
    // LuaJIT keeps its memory at low addresses, and crash reports name fixed ones
    "/DYNAMICBASE:NO",
    // the foreign libraries are compiled with /GL
    "/LTCG",
    "/IGNORE:4099",
    "/EXPORT:NvOptimusEnablement,DATA",
    "/EXPORT:AmdPowerXpressRequestHighPerformance,DATA",
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=XR_FOREIGN");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let root = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    let built = env::var("XR_FOREIGN").map_or_else(|_| root.join("_build/_game/bin_dbg/x64/Release"), PathBuf::from);
    println!("cargo:rustc-link-search=native={}", built.display());
    for folder in FOLDERS {
        println!("cargo:rustc-link-search=native={}", root.join(folder).display());
    }
    let [dx11, dx12, vulkan] = ["DX11", "DX12", "VULKAN"].map(|it| env::var_os(format!("CARGO_FEATURE_{it}")).is_some());
    assert!(
        u32::from(dx11) + u32::from(dx12) + u32::from(vulkan) == 1,
        "one of AnomalyDX11.exe, AnomalyDX12.exe and AnomalyVulkan.exe: for the others, --no-default-features --features dx12 or vulkan"
    );
    for library in LIBRARIES.iter().chain(if dx11 { &DX11[..] } else { &[] }) {
        println!("cargo:rustc-link-arg-bins={library}.lib");
    }
    if !dx11 {
        NO_DLSS.iter().for_each(|it| println!("cargo:rustc-link-arg-bins={it}"));
    }
    for option in OPTIONS {
        println!("cargo:rustc-link-arg-bins={option}");
    }
    let engine = root.join("src/xrEngine");
    for file in ["resource.rc", "resource.h", "stalker_cs.ico", "splash_xrcs_en.bmp"] {
        println!("cargo:rerun-if-changed={}", engine.join(file).display());
    }
    if cfg!(windows) {
        resources(&engine);
    }
}

/// Compiles resource.rc with the newest `rc.exe` of the Windows SDK.
fn resources(engine: &Path) {
    let kit = PathBuf::from(env::var("ProgramFiles(x86)").expect("the folder of 32-bit programs")).join("Windows Kits/10");
    let version = fs::read_dir(kit.join("bin"))
        .expect("the Windows SDK")
        .filter_map(|it| it.ok()?.file_name().into_string().ok())
        .filter(|name| kit.join("bin").join(name).join("x64/rc.exe").exists() && kit.join("Include").join(name).exists())
        .max_by_key(|name| name.split('.').map(|part| part.parse().unwrap_or(0)).collect::<Vec<u32>>())
        .expect("rc.exe in the Windows SDK");
    let headers = kit.join("Include").join(&version);
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("resource.res");
    let ends = Command::new(kit.join("bin").join(&version).join("x64/rc.exe"))
        .arg("/nologo")
        .arg("/i").arg(headers.join("um"))
        .arg("/i").arg(headers.join("shared"))
        .arg("/fo").arg(&out)
        .arg("resource.rc")
        .current_dir(engine)
        .status()
        .expect("rc.exe runs");
    assert!(ends.success(), "resource.rc does not compile");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
