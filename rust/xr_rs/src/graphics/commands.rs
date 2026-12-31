//! The renderer's console commands that do more than setting a value, and what they understand and say: which ways to
//! darken corners exclude each other, how the places of depth of field have to follow each other, when a scaler of the
//! picture needs a restart. Port of the classes in `src/Layers/xrRender/xrRender_console.cpp`, with [`parts`].
//! The other commands and all values are in [`super::settings`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.
#![allow(clippy::missing_safety_doc)]

use super::device::parts;
use super::settings::*;
use super::texture_upkeep::xr_rs_textures_memory;
use super::{library, model_pool, upscaler};
use crate::file_system::game;
use crate::gpu::dx11::card_memory::{Kind, xr_rs_card_memory_used};
use crate::gpu::dx11::drawing_states::xr_rs_states_anisotropy;
use crate::gpu::timeline;
use crate::num::{atof, scan_floats, strtof};
use crate::shader_bus_ffi::SharedBus;
use crate::shader_bus_lanes::{UINTS, value_text};
use crate::shader_bus_state::Bus;
use crate::text_and_console::console;
use crate::text_and_console::numbers::fixed;
use crate::text_and_console::settings::{Choice, Command, Setting, choices, execute, say};
use std::ffi::{CStr, CString, c_char};
use std::ptr::null;

/// Of `ps_r2_ls_flags`
const GLOBAL_MATERIAL: u32 = 1 << 8;
/// Flags of `ps_r2_ls_flags_ext`; the header checks them.
const SSAO_OPT_DATA: u32 = 1 << 1;
const SSAO_HALF_DATA: u32 = 1 << 2;
const SSAO_HBAO: u32 = 1 << 3;
const SSAO_HDAO: u32 = 1 << 4;

/// The quality and flags for a way to darken corners: 0 none, 1 the plain one, 2 HDAO, 3 HBAO
fn ssao(mode: u32, quality: u32, flags: u32) -> (u32, u32) {
    let (on, off) = match mode {
        0 => return (0, flags & !(SSAO_HBAO | SSAO_HDAO)),
        1 => (0, SSAO_HBAO | SSAO_HDAO | SSAO_HALF_DATA),
        2 => (SSAO_HDAO, SSAO_HBAO | SSAO_OPT_DATA | SSAO_HALF_DATA),
        3 => (SSAO_HBAO | SSAO_OPT_DATA, SSAO_HDAO),
        _ => return (quality, flags),
    };
    (quality.max(1), flags & !off | on)
}

/// How far apart the near end, the focus and the far end of depth of field are at least
const DOF_GAP: f32 = 0.1;

/// Why one of the three places cannot be `v`, and the command that shows the one in its way. `which`: 0 the near end,
/// 1 the focus, 2 the far end
fn dof_refusal(which: u32, v: f32, [near, focus, far]: [f32; 3]) -> Option<(&'static CStr, &'static CStr)> {
    match which {
        0 if v > focus - DOF_GAP => Some((c"float value less or equal to r2_dof_focus-0.1", c"r2_dof_focus")),
        1 if v > far - DOF_GAP => Some((c"float value less or equal to r2_dof_far-0.1", c"r2_dof_far")),
        1 if v < near + DOF_GAP => Some((c"float value greater or equal to r2_dof_far-0.1", c"r2_dof_near")),
        2 if v < focus + DOF_GAP => Some((c"float value greater or equal to r2_dof_focus+0.1", c"r2_dof_focus")),
        _ => None,
    }
}

const NO_SCALER: i32 = 0;
const FSR: i32 = 1;
const DLSS: i32 = 2;

/// Whether the picture has to be started anew. At full resolution (quality 0) nothing changes its size.
fn scaler_restarts(before: i32, wanted: i32, quality: u32) -> bool {
    quality > 0 && if wanted == NO_SCALER { before != NO_SCALER } else { before == NO_SCALER }
}

/// `real` is drawn and scaled up to `target`.
fn scaler_text(scaler: i32, scale: f32, real: [u32; 2], target: [u32; 2]) -> Option<String> {
    let name = match scaler {
        NO_SCALER => return Some("- UPSCALING Disabled. Enable any upscaling tech to apply the multiplicator.".into()),
        FSR => "FSR",
        DLSS => "DLSS",
        _ => return None,
    };
    let percent = (scale * 100.0) as i32;
    let ([rw, rh], [tw, th]) = (real, target);
    Some(format!(
        "- Current UPSCALING : [ {name} ] at [ {percent}% ] resolution. [ {rw}x{rh} ] -> [ {tw}x{th} ]\n\
         # 1.0  : DLAA/NativeAA\n# 0.66 : Quality\n# 0.58 : Balanced\n# 0.5  : Performance\n# 0.33 : Ultra Performance"
    ))
}

/// Which two of the four materials a number lies between, for `r2_gmaterial`
fn material_text(value: f32) -> String {
    const NAMES: [&str; 4] = ["oren", "blin", "phong", "metal"];
    let whole = value.floor();
    let first = whole as usize % 4;
    format!("* material set to [{}]-[{}], with lerp of [{}]", NAMES[first], NAMES[(first + 1) % 4], fixed(value - whole, 6))
}

/// Bytes of vertices, indices and render targets, each on the graphics card, managed by Direct3D and in the
/// computer's memory, and of all textures
fn memory_text([vertices, indices, targets]: [[f32; 3]; 3], textures: f32) -> [String; 6] {
    let mb = |bytes: f32| bytes / 1024.0 / 1024.0;
    let [v, i, t] = [vertices, indices, targets].map(|pools| pools.map(mb));
    let textures = mb(textures);
    let line = |name: &str, [a, b, c]: [f32; 3]| format!("{name}\t \t {a:.6} \t {b:.6} \t {c:.6} ");
    [
        "memory usage  mb \t \t video    \t managed      \t system \n".into(),
        line("vertex buffer      ", v),
        line("index buffer      ", i),
        line("textures          ", [0.0, textures, 0.0]),
        line("R-Targets         ", t),
        line("\nTotal             ", [v[0] + i[0] + t[0], textures + v[1] + i[1] + t[1], v[2] + i[2] + t[2]]),
    ]
}

/// How many cells of grass there are from the middle to each side, twice, and where it has faded
fn grass(radius: i32) -> (u32, f32) {
    let size = ((radius as f32 / 4.0).floor() as i32 * 2) as u32;
    (size, size.wrapping_mul(2) as f32 - 0.5)
}

/// For all three places at once: 0 good, 1 not three numbers, 2 in the wrong order or too near each other
fn dof_wrong(args: &[u8]) -> u32 {
    let mut v = [0.0; 3];
    if scan_floats(args, &mut v) != 3 {
        return 1;
    }
    let [near, focus, far] = v;
    if near > focus - DOF_GAP || far < focus + DOF_GAP { 2 } else { 0 }
}

// ---- the commands ----

fn has_device() -> bool {
    // SAFETY: it stays; without a graphics card this is null.
    unsafe { !(*parts().screen).device.is_none() }
}
/// The shaders can do with scalers.
fn has_scalers() -> bool {
    // SAFETY: it stays.
    unsafe { (*parts().options).ssfx.is_24 }
}
/// The game was started with MSAA.
fn has_msaa() -> bool {
    // SAFETY: as above
    unsafe { (*parts().options).dx10_msaa }
}
fn list_models() {
    extern "C" fn line(text: *const c_char) {
        // SAFETY: a text of the list
        say(unsafe { CStr::from_ptr(text) }.to_bytes());
    }
    model_pool::xr_rs_pool_dump(line);
}
fn bus() -> &'static SharedBus {
    // SAFETY: it is there from the start to the end.
    unsafe { &*(parts().bus)() }
}

const LEAST: [f32; 4] = [-100.0; 4];
const MOST: [f32; 4] = [100.0; 4];
const FAR: f32 = 10000.0;

const fn old(command: Command) -> Command {
    command.runs(old_shader_value)
}

/// The commands of the renderer that do more than setting a value
pub static COMMANDS: &[Command] = &[
    ps_Preset.choice(c"_preset", &PRESETS).runs(preset),
    Command::does(c"dump_resources", |_, _| {
        list_models();
        unsafe { library::xr_rs_shaders_dump(true) };
    }),
    Command::does(c"screenshot", screenshot).not_alone(),
    Command::does(c"stat_models", |_, _| list_models()),
    // The window turns it on, so it is not kept.
    ps_r__gpu_timeline.int(c"r__gpu_timeline", 0, 1).not_saved(),
    Command::does(c"gpu_timeline", show_timeline).about(
        "opens the performance window, on a tab when named, freeze toggles the hold, log writes scope times since the last log and the frame stats",
    ),
    Command::does(c"details_reload", details_reload),
    ps_r__tf_Anisotropic.int(c"r__tf_aniso", 1, 16).runs(|c, args| { c.set(args); anisotropy() }).when_told(anisotropy),
    ps_r__tf_Mipbias.float(c"r__tf_mipbias", -3.0, 3.0).runs(|c, args| { c.set(args); mip_bias() }).when_told(mip_bias),
    ps_r2_gmaterial.float(c"r2em", 0.0, 4.0).runs(material),
    old(ps_dev_param_1.four(c"shader_param_1", LEAST, MOST)),
    old(ps_dev_param_2.four(c"shader_param_2", LEAST, MOST)),
    old(ps_dev_param_3.four(c"shader_param_3", LEAST, MOST)),
    old(ps_dev_param_4.four(c"shader_param_4", LEAST, MOST)),
    old(ps_dev_param_5.four(c"shader_param_5", LEAST, MOST)),
    old(ps_dev_param_6.four(c"shader_param_6", LEAST, MOST)),
    old(ps_dev_param_7.four(c"shader_param_7", LEAST, MOST)),
    old(ps_dev_param_8.four(c"shader_param_8", LEAST, MOST)),
    Command::does(c"bus_list", bus_list),
    Command::does(c"bus_get", bus_get).about("lane id"),
    Command::does(c"bus_force", bus_force).about("lane id and four floats"),
    Command::does(c"bus_release", bus_release).about("lane id"),
    ps_r_nvreflex_token.choice(c"ssfx_reflex", &REFLEX).runs(|c, args| {
        c.set(args);
        let mode = ps_r_nvreflex_token.get();
        ps_ssfx_reflex.set(mode as i32);
        if has_device() {
            upscaler::set_reflex(mode);
        }
    }),
    ps_r_dlsspreset_token.choice(c"ssfx_dlss_preset", &DLSS_PRESETS).runs(|c, args| {
        c.set(args);
        upscaler::dlss_changed();
    }),
    ps_r_upscaler_qual_token.choice(c"ssfx_upscaler_resolution", &SCALER_QUALITY).runs(scaler_quality).when_told(tell_scaler),
    Command { list: Some(usable_scalers), ..ps_r_upscaler_token.choice(c"ssfx_upscaler", &SCALERS).runs(scaler) },
    ps_ssfx_shadow_cascades.three(c"ssfx_shadow_cascades", [1.0; 3], [300.0; 3]),
    Command { text: Some(dof_text), ..ps_r2_dof.three(c"r2_dof", [-FAR, -FAR, 0.0], [FAR; 3]).runs(dof) }
        .about("vector3 in range [-10000.000000,-10000.000000,0.000000]-[10000.000000,10000.000000,10000.000000]"),
    // r2_dof keeps all three.
    ps_r2_dof.at(0).float(c"r2_dof_near", -FAR, FAR).runs(|c, args| dof_place(0, c, args)).not_saved(),
    ps_r2_dof.at(1).float(c"r2_dof_focus", -FAR, FAR).runs(|c, args| dof_place(1, c, args)).not_saved(),
    ps_r2_dof.at(2).float(c"r2_dof_far", 0.0, FAR).runs(|c, args| dof_place(2, c, args)).not_saved(),
    ps_r_ssao_mode.choice(c"r2_ssao_mode", &SSAO_MODES).runs(|c, args| {
        c.set(args);
        let (quality, flags) = ssao(ps_r_ssao_mode.get(), ps_r_ssao.get(), ps_r2_ls_flags_ext.get());
        ps_r_ssao.set(quality);
        ps_r2_ls_flags_ext.set(flags);
    }),
    ps_r__detail_radius.int(c"r__detail_radius", 10, 350).runs(|c, args| {
        c.set(args);
        let (size, fade) = grass(ps_r__detail_radius.get());
        dm_current_size.set(size);
        dm_current_fade.set(fade);
    }),
    Command::does(c"render_memory_stats", |_, _| {
        // Direct3D 11 has no pools: all of it stands where the managed one was.
        let used = [Kind::Vertices, Kind::Indices, Kind::Targets].map(|kind| [0.0, xr_rs_card_memory_used(kind) as f32, 0.0]);
        let textures = xr_rs_textures_memory();
        for line in memory_text(used, textures.base.wrapping_add(textures.maps) as f32) {
            say(line);
        }
    }),
];

static PRESETS: [Choice; 6] = choices([(c"Minimum", 0), (c"Low", 1), (c"Default", 2), (c"High", 3), (c"Extreme", 4)]);
static SSAO_MODES: [Choice; 5] = choices([(c"disabled", 0), (c"default", 1), (c"hdao", 2), (c"hbao", 3)]);
static DLSS_PRESETS: [Choice; 7] = choices([(c"default", 0), (c"preset_f", 6), (c"preset_j", 10), (c"preset_k", 11), (c"preset_l", 12), (c"preset_m", 13)]);
static SCALERS: [Choice; 4] = choices([(c"off", 0), (c"fsr", 1), (c"dlss", 2)]);
static REFLEX: [Choice; 4] = choices([(c"off", 0), (c"on", 1), (c"on+boost", 2)]);
static SCALER_QUALITY: [Choice; 6] = choices([(c"dlaa/nativeaa", 0), (c"quality", 2), (c"balanced", 3), (c"performance", 4), (c"ultra performance", 5)]);

fn anisotropy() {
    if has_device() {
        unsafe { xr_rs_states_anisotropy((*parts().screen).device, ps_r__tf_Anisotropic.get().clamp(1, 16) as u32) };
    }
}
fn mip_bias() {
    if has_device() {
        unsafe { upscaler::xr_rs_upscaling_mip_bias((*parts().screen).device, &*parts().upscaling, ps_r__tf_Mipbias.get()) };
    }
}

fn preset(c: &'static Command, args: &[u8]) {
    c.set(args);
    const FILES: [&CStr; 5] = [c"rspec_minimum.ltx", c"rspec_low.ltx", c"rspec_default.ltx", c"rspec_high.ltx", c"rspec_extreme.ltx"];
    let path = game::files().path_in(c"$game_config$", FILES[ps_Preset.get() as usize].to_bytes());
    execute([b"cfg_load ", &path[..]].concat());
}

/// The first word, as `sscanf` finds it, of at most `most` letters, and what is behind it
fn word(args: &[u8], most: usize) -> Option<(&[u8], &[u8])> {
    let args = after_spaces(args);
    let len = args.iter().take(most).take_while(|&&c| !is_space(c)).count();
    (len > 0).then(|| args.split_at(len))
}
fn is_space(c: u8) -> bool {
    matches!(c, b' ' | 9..=13)
}
fn after_spaces(text: &[u8]) -> &[u8] {
    &text[text.iter().take_while(|&&c| is_space(c)).count()..]
}

fn screenshot(_: &'static Command, args: &[u8]) {
    let name = word(args, usize::MAX).and_then(|(name, _)| CString::new(name).ok());
    unsafe { (parts().screenshot)(name.as_ref().map_or(null(), |n| n.as_ptr())) };
}

fn show_timeline(_: &'static Command, args: &[u8]) {
    let what = match args {
        b"freeze" => 1,
        b"log" => 2,
        b"" | b"overview" | b"cpu" | b"gpu" => 0,
        _ => return say("~ usage: gpu_timeline [overview|cpu|gpu|freeze|log]"),
    };
    let page = CString::new(args).unwrap_or_default();
    // SAFETY: the thread of the console, and the names above
    unsafe {
        match what {
            0 => timeline::xr_rs_timeline_open(page.as_ptr(), *parts().is_ready != 0),
            1 => timeline::xr_rs_timeline_freeze(),
            _ => timeline::xr_rs_timeline_log(),
        }
    }
}

fn details_reload(_: &'static Command, _: &[u8]) {
    if unsafe { *parts().level_loaded != 0 } {
        details_reload_pending.set(true);
    } else {
        say("! details_reload: no level loaded");
    }
}

fn material(c: &'static Command, args: &[u8]) {
    let flags = ps_r2_ls_flags.get();
    match args {
        b"on" => ps_r2_ls_flags.set(flags | GLOBAL_MATERIAL),
        b"off" => ps_r2_ls_flags.set(flags & !GLOBAL_MATERIAL),
        _ => {
            c.set(args);
            if flags & GLOBAL_MATERIAL != 0 {
                say(material_text(ps_r2_gmaterial.get()));
            }
        }
    }
}

// ---- scalers of the picture ----

/// What this computer can use, for menus and the hints of the console. Stays until it is asked for again.
fn usable_scalers() -> *const Choice {
    if !has_device() {
        return SCALERS.as_ptr();
    }
    static USABLE: Setting<[Choice; 4]> = Setting::new([Choice { name: null(), id: 0 }; 4]);
    let next_start = has_scalers() && has_msaa(); // not tried yet
    let mut usable = [Choice { name: null(), id: 0 }; 4];
    let can_use = |c: &&Choice| !c.name.is_null() && (c.id == NO_SCALER || next_start || upscaler::works(c.id));
    for (to, from) in usable.iter_mut().zip(SCALERS.iter().filter(can_use)) {
        *to = *from;
    }
    USABLE.set(usable);
    USABLE.as_ptr().cast()
}

fn scaler(c: &'static Command, args: &[u8]) {
    c.set(args);
    let wanted = ps_r_upscaler_token.get() as i32;
    if !has_device() {
        ps_ssfx_upscaler.set(wanted);
        return;
    }
    let name = match wanted {
        FSR => "AMD FSR",
        DLSS => "NVIDIA DLSS",
        _ => "",
    };
    let before = ps_ssfx_upscaler.get();
    if !name.is_empty() && !upscaler::works(wanted) {
        say(format!("! {name} isn't available in your system."));
        // They are only started with the game, and not while MSAA is on. A choice made then is kept for the next start.
        // Otherwise it can't be had here at all.
        if has_scalers() && (has_msaa() || ps_r3_msaa.get() != 0) {
            say("! Disable MSAA and restart the game if you want to use upscaling.");
        } else {
            ps_r_upscaler_token.set(before as u32);
        }
        return;
    }
    ps_ssfx_upscaler.set(wanted);
    // The resolution may have changed while DLSS was off, and at native resolution nothing restarts.
    if wanted == DLSS {
        upscaler::dlss_changed();
    }
    if scaler_restarts(before, wanted, ps_r_upscaler_qual_token.get()) {
        execute("vid_restart");
    }
}

fn tell_scaler() {
    let p = parts();
    // SAFETY: they stay.
    let (scale, real, target) = unsafe { (*p.scale, *p.real_size, *p.target_size) };
    if let Some(text) = scaler_text(ps_ssfx_upscaler.get(), scale, real, target) {
        say(text);
    }
}

fn scaler_quality(c: &'static Command, args: &[u8]) {
    // Kept without a scaler too, so that a saved choice isn't lost
    let before = ps_r_upscaler_qual_token.get();
    c.set(args);
    if ps_r_upscaler_qual_token.get() == before || ps_ssfx_upscaler.get() == NO_SCALER {
        tell_scaler();
    } else if has_device() {
        execute("vid_restart");
    }
}

// ---- depth of field ----

fn dof_text() -> Vec<u8> {
    ps_r2_dof.get().map(|v| fixed(v, 6)).join(",").into()
}

fn dof(c: &'static Command, args: &[u8]) {
    match dof_wrong(args) {
        0 => {
            c.set(args);
            unsafe { (parts().depth_of_field)(&ps_r2_dof.get()) };
        }
        why => {
            c.refuse();
            if why == 2 {
                say("x <= y - 0.1");
                say("y <= z - 0.1");
            }
        }
    }
}

/// Near, focus or far alone
fn dof_place(which: u32, c: &'static Command, args: &[u8]) {
    if let Some((right, show)) = dof_refusal(which, atof(args) as f32, ps_r2_dof.get()) {
        say([b"~ Invalid syntax in call to '", c.name.to_bytes(), b"'"].concat());
        say([b"~ Valid arguments: ", right.to_bytes()].concat());
        execute(show.to_bytes());
        return;
    }
    c.set(args);
    unsafe { (parts().depth_of_field)(&ps_r2_dof.get()) };
}

// ---- the lanes that scripts give to shaders ----

fn old_shader_value(c: &'static Command, args: &[u8]) {
    let Some(v) = console::read_floats(args, &LEAST, &MOST) else { return c.refuse() };
    // SAFETY: only commands with four numbers run this.
    unsafe { c.value.cast::<[f32; 4]>().write(v) };
    unsafe { (parts().old_command)(c.name.as_ptr()) };
}

/// Looks something up in the bus, and says the lines that this makes once it is free again.
fn look(lines: impl FnOnce(&mut Bus) -> Vec<Vec<u8>>) {
    for line in bus().with(lines) {
        say([b"[SHADER-BUS] ", &line[..]].concat());
    }
}

fn bus_list(_: &'static Command, _: &[u8]) {
    look(|bus| {
        let mut lines = vec![format!("{} lanes", bus.count()).into_bytes()];
        for at in 0..bus.count() {
            // SAFETY: a lane stays where it is.
            let l = unsafe { &*bus.at(at) };
            let mut tags = Vec::new();
            if !l.rows_bound.is_empty() || l.rows_declared > 1 {
                tags.extend(format!(" rows {}/{}", l.rows_bound.len(), l.rows_declared).bytes());
            }
            if l.kind == UINTS {
                tags.extend(b" uint");
            }
            let id = l.id.text().to_bytes();
            if id.starts_with(b"obj_") {
                tags.extend(format!(" objects {}", l.objects).bytes());
            }
            if !l.texture_bound.is_empty() {
                tags.extend([b" texture '", l.texture_bound.text().to_bytes(), b"'"].concat());
            }
            let counts = format!(" changes {} writes {} bound frame {}]", l.changes as i32, l.writes as i32, l.bound_frame as i32);
            let how = |not_forced: &'static str| if l.is_forced { "forced" } else { not_forced }.as_bytes();
            lines.push(if l.registered {
                let value = value_text(l.kind == UINTS, &l.bound);
                let [owner, description] = [l.owner, l.description].map(|w| w.text().to_bytes());
                [b"bus_", id, b" owner '", owner, b"' = ", value.as_bytes(), b" ", description, b" [", how("registered"), counts.as_bytes(), &tags].concat()
            } else {
                [b"bus_", id, b" declared by shaders, not registered [", how("declared"), counts.as_bytes(), &tags].concat()
            });
        }
        let old = COMMANDS.iter().filter(|c| c.name.to_bytes().starts_with(b"shader_param_"));
        lines.extend(old.map(|c| {
            // SAFETY: each of these has four numbers.
            let value = value_text(false, unsafe { &*c.value.cast() });
            [c.name.to_bytes(), b" legacy = ", value.as_bytes()].concat()
        }));
        lines
    });
}

/// For lines that tell what was wrong
fn bus_refuses(line: impl Into<Vec<u8>>) {
    say([b"~ [SHADER-BUS] ", &line.into()[..]].concat());
}
fn no_lane(id: &[u8]) {
    bus_refuses([b"no lane with id ", id].concat());
}

fn bus_get(_: &'static Command, args: &[u8]) {
    if args.is_empty() {
        return bus_refuses("usage bus_get <id>");
    }
    let id = CString::new(args).unwrap_or_default();
    let mut found = false;
    look(|bus| {
        let Some(l) = bus.lane(&id) else { return vec![] };
        found = true;
        let whole = l.kind == UINTS;
        let mut lines = vec![[b"bus_", args, b" = ", value_text(whole, &l.bound).as_bytes()].concat()];
        if l.id.text().to_bytes().starts_with(b"obj_") {
            lines.push([b"bus_", args, format!(" is the default, {} objects have their own value", l.objects).as_bytes()].concat());
        }
        if !l.texture_bound.is_empty() {
            lines.push([b"$user$bus_", args, b" shows '", l.texture_bound.text().to_bytes(), b"'"].concat());
        }
        // rows past row 0 that have a value, up to sixteen in all
        for (r, row) in l.rows_bound.iter().enumerate().take(16).skip(1) {
            lines.push([b"bus_", args, format!("[{r}] = {}", value_text(whole, row)).as_bytes()].concat());
        }
        lines
    });
    if !found {
        no_lane(args);
    }
}

/// `%u` of `sscanf`
fn scan_uint(text: &[u8]) -> Option<(u32, usize)> {
    let text_start = after_spaces(text);
    let sign = matches!(text_start.first(), Some(b'+' | b'-')) as usize;
    let digits = text_start[sign..].iter().take_while(|c| c.is_ascii_digit()).count();
    let number = text_start[sign..sign + digits].iter().fold(0u64, |n, c| n.saturating_mul(10).saturating_add((c - b'0').into()));
    let number = if text_start.first() == Some(&b'-') { number.wrapping_neg() } else { number };
    (digits > 0).then_some((number as u32, text.len() - text_start.len() + sign + digits))
}

/// Four numbers with spaces between them
fn four<T: Copy + Default>(mut text: &[u8], scan: fn(&[u8]) -> Option<(T, usize)>) -> Option<[T; 4]> {
    let mut all = [T::default(); 4];
    for to in &mut all {
        text = after_spaces(text);
        let (number, len) = scan(text)?;
        *to = number;
        text = &text[len..];
    }
    Some(all)
}

fn bus_force(_: &'static Command, args: &[u8]) {
    let Some((id, rest)) = word(args, 63) else { return bus_refuses("usage bus_force <id> x y z w") };
    let name = CString::new(id).unwrap_or_default();
    let bus = bus();
    let whole = bus.with(|bus| bus.lane(&name).is_some_and(|l| l.kind == UINTS));
    // a uint lane takes four unsigned values bit for bit
    let value = if whole {
        let Some(value) = four(rest, scan_uint) else {
            return bus_refuses("usage bus_force <id> a b c d, four unsigned values on a uint lane");
        };
        value
    } else {
        let Some(value) = four(rest, strtof) else { return bus_refuses("usage bus_force <id> x y z w") };
        if !value.iter().all(|v| v.is_finite()) {
            return bus_refuses("bus_force needs finite values");
        }
        value.map(f32::to_bits)
    };
    if !bus.with(|bus| bus.force(&name, Some(value))) {
        return no_lane(id);
    }
    say([b"[SHADER-BUS] bus_", id, b" forced to ", value_text(whole, &value).as_bytes()].concat());
}

fn bus_release(_: &'static Command, args: &[u8]) {
    let Some((id, _)) = word(args, 63) else { return bus_refuses("usage bus_release <id>") };
    let name = CString::new(id).unwrap_or_default();
    if bus().with(|bus| bus.force(&name, None)) {
        say([b"[SHADER-BUS] bus_", id, b" released"].concat());
    } else {
        no_lane(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners() {
        assert_eq!(ssao(0, 3, SSAO_HBAO | SSAO_OPT_DATA), (0, SSAO_OPT_DATA));
        assert_eq!(ssao(2, 0, SSAO_HBAO | 1), (1, SSAO_HDAO | 1));
        assert_eq!(ssao(3, 4, SSAO_HDAO | SSAO_HALF_DATA), (4, SSAO_HBAO | SSAO_OPT_DATA | SSAO_HALF_DATA));
    }

    #[test]
    fn depth_of_field() {
        let now = [1.0, 2.0, 3.0];
        assert!(dof_refusal(0, 1.5, now).is_none() && dof_refusal(0, 1.95, now).is_some());
        assert_eq!(dof_refusal(1, 0.5, now).unwrap().1, c"r2_dof_near");
        assert_eq!(dof_refusal(1, 5.0, now).unwrap().1, c"r2_dof_far");
        assert!(dof_refusal(2, 2.05, now).is_some());
    }

    #[test]
    fn scalers() {
        assert!(scaler_restarts(NO_SCALER, FSR, 1) && scaler_restarts(DLSS, NO_SCALER, 1));
        assert!(!scaler_restarts(DLSS, FSR, 1) && !scaler_restarts(NO_SCALER, FSR, 0));
        assert_eq!(scaler_text(7, 1.0, [1; 2], [1; 2]), None);
    }
}
