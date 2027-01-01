# xrRS-Monolith

The X-Ray Monolith engine of S.T.A.L.K.E.R. Anomaly, translated from C++ to Rust.

This is a fork of [themrdemonized/xray-monolith](https://github.com/themrdemonized/xray-monolith), the "Modded Exes" for Anomaly 1.5.3.
It is a translation of its release **2026.12.31**. None of the engine's own C++ is left: about 453,000 lines of Rust do its work. Libraries
by others, such as LuaJIT, OpenAL Soft and the upscalers, are still C and C++.

It is a program for the game, not the game. **You need your own copy of [Anomaly 1.5.3](https://www.moddb.com/mods/stalker-anomaly).**

> **This is an early test version.** It was tried in base Anomaly and, only briefly, in GAMMA, on one PC. Install it into a copy of your game, and keep a copy of your saves.

## Three renderers

| Program | Draws with | State |
|---|---|---|
| `AnomalyDX11AVX.exe` | DirectX 11 | **recommended**, with DLSS and FSR |
| `AnomalyDX12.exe` | DirectX 12 | test version, no DLSS or FSR yet |
| `AnomalyVulkan.exe` | Vulkan | test version, no DLSS or FSR yet |

It is the same engine with the same saves. If DirectX 12 or Vulkan gives you trouble, go back to DirectX 11. Both can hitch the first
time something is seen, and in our tests they were slower than DirectX 11. Vulkan has no tessellation yet. Neither was tried on AMD or Intel cards, in long
sessions or in HDR. If something goes wrong, the log in `appdata\logs` usually names it.

## Install

**You need:** Anomaly 1.5.3, 64-bit Windows 10 (1903) or newer, a DirectX 11 graphics card, a processor with AVX, and the latest
[Visual C++ Redistributable](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist). DirectX 12 needs a graphics card that
supports it, and Vulkan a driver with Vulkan 1.3.

Get the newest `xrRS-Monolith-….zip` from [Releases](https://github.com/VibecodedCor/xrRS-Monolith/releases), not one of the "Source code" files, and
unpack it somewhere. Inside are:

| In the zip | What it is |
|---|---|
| `xrRS-Launcher.exe` | our launcher, starts any of the three renderers. You can put it anywhere |
| `bin` | the engine, once for each renderer |
| `gamedata` | the scripts, configs and shaders that the engine needs |
| `xrRS-Monolith` | readme and licences, not needed to play |

Then follow **one** of the two guides:

- [Normal install](#normal-install), if you play Anomaly without a mod manager
- [Install with Mod Organizer 2](#install-with-mod-organizer-2), if your mods or your modpack are in MO2

### Normal install

1. **Copy your whole Anomaly folder.** Install into the copy and keep the original. It is your way back.
2. **Copy `bin` and `gamedata`** from the zip into the copied Anomaly folder, next to the launcher. Say yes when Windows asks to replace files.
3. **Start `xrRS-Launcher.exe`** and choose the copied folder. If it isn't in the list, add it.
4. **Clear the compiled shaders** once, under Options.
5. **Choose a renderer and play.** The first start of each one takes longer, because the shaders are compiled again.

Anomaly's own launcher still works for DirectX 11: delete the shader cache there, choose DX11 and tick AVX.

**To go back,** play from your original folder.

### Install with Mod Organizer 2

> **GAMMA got one short check:** with each renderer a level loaded, a scoped gun fired, and a save was written and loaded again. Long sessions, real fights
> and other levels were not tried there. Keep a copy of your saves. Anguish and other modpacks are not tested with it.
> They bring their own shaders and scripts, which may not fit, for example the grass under Screen Space Shaders. Back up first.

The engine goes in by hand, because it belongs into the game's folder. Only `gamedata` becomes a mod.

1. **Close the game and MO2. Back up** the `bin` folder of the Anomaly that MO2 starts, and your saves (`appdata\savedgames`).
2. **Copy `bin`** from the zip into that Anomaly folder. Say yes when Windows asks to replace files.
3. **Open MO2 and copy your profile** (the profiles button above the mod list), so that your old mod list stays as it is. Use the copy from here on.
4. **Make an empty mod:** right-click in the mod list on the left, choose *Create empty mod* (it may be under *All Mods*), and call it `xrRS-Monolith`.
5. **Copy `gamedata` into it:** right-click the new mod, choose *Open in Explorer*, and copy the folder `gamedata` from the zip there. The mod then holds one
   folder named `gamedata`, not the files of it alone.
6. **Give it the lowest priority:** sort the mod list by *Priority*, move `xrRS-Monolith` to the very top, and tick it. In MO2 the mods further down win, so your
   other mods, such as Screen Space Shaders, keep their own files.
7. **Delete the shader cache:** the button in Anomaly's launcher, or the folder `appdata\shaders_cache`.
8. **Start it.** Either run DX11 with AVX from MO2 as usual, or start `xrRS-Launcher.exe` on its own, not from inside MO2, and choose your modpack, the
   copied profile and a renderer. It starts the game through MO2. The first start takes longer, because the shaders are compiled again.

Do not put `xrRS-Monolith` at the bottom of the list: its plain shaders would replace those of your shader mods.

**To go back,** choose your old profile in MO2, put your backup of `bin` back, and delete the shader cache again.

## What is different from upstream 2026.12.31

The aim is the same game. These are the differences:

- **New:** DirectX 12 and Vulkan, as test versions, and a launcher.
- **Gone:** the DX8, DX9 and DX10 renderers, and the old multiplayer modes (deathmatch, team deathmatch, artefact hunt, capture the artefact).
- **Repaired:** crashes and mistakes of the old engine that turned up during the translation, listed in [docs/engine-fixes.md](docs/engine-fixes.md).
- **Menu:** the basic video page has rows for DLSS and FSR. The upscalers are upstream's, and need the Screen Space Shaders mod.
- **Intro:** a 19 second film of this engine plays before the main menu. Esc skips it, and the launch option `-skiplogo` turns it off. A mod with its own intro
  keeps that one.
- **Launcher:** lists your Anomaly folders and MO2 modpacks, and starts one with the profile, renderer and settings that you choose. It doesn't go online. It
  keeps its list in `%LOCALAPPDATA%\xrRS-Launcher`, and the settings in the game's own `commandline.txt`. Windows may warn about it, because it isn't signed.
- **Badge:** the orange crab in the main menu opens this page in your browser.
- **Drawing on several threads (DX11):** designed anew for this engine, and on by default. If the picture flickers or looks wrong, turn it off with
  `r2_mt_render 0` in the console, or in the Modded Exes options under Optimizations.

Everything else that the Modded Exes offer (DLTX, DXML, the shader bus, script functions, console commands) is described in
[upstream's readme](docs/UPSTREAM-README.md), kept as it was for 2026.12.31, and in [docs](docs). What was taken over from the last update is in
[docs/update-2026.12.31.md](docs/update-2026.12.31.md). The parts of upstream's readme and of `docs/mt_renderer.md` about installing, building and other
renderers, and about C++ code, are about the C++ version.

## Build it

You need:

- Visual Studio 2026 with "Desktop development with C++" and the v145 toolset, for the foreign libraries
- a Windows 10 or 11 SDK
- [Rust](https://rustup.rs) with the target `x86_64-pc-windows-msvc`

In a Developer Command Prompt:

```bat
git clone https://github.com/VibecodedCor/xrRS-Monolith
cd xrRS-Monolith
msbuild src\engine-vs2026.sln /m /p:Configuration=DX11-AVX /p:Platform=x64 /p:PostBuildEventUseInBuild=false
```

`DX11` instead of `DX11-AVX` makes the exe for processors without AVX. The solution calls `cargo` by itself. The program lands in `_build\_game\bin_dbg`.
Beside it belong the DLLs of `src\lib` and `sdk\binaries`; `gamedata` goes into the game's folder.

DirectX 12 and Vulkan come after that, because they use the foreign libraries that it built. In PowerShell, in the same folder:

```powershell
$env:XR_FOREIGN = "$pwd\_build\_game\bin_dbg\x64\Release-AVX"
cd rust\engine
cargo build --release --locked --target x86_64-pc-windows-msvc --no-default-features --features dx12
cargo build --release --locked --target x86_64-pc-windows-msvc --no-default-features --features vulkan
```

They land in `rust\engine\target\x86_64-pc-windows-msvc\release`. The launcher needs neither of them: `cargo build --release` in `rust\launcher`.

The programs in the releases were built with Visual Studio 2026 (MSVC 14.52.37025), Windows SDK 10.0.26100.0 and Rust 1.100.1, with the settings that are in
the `Cargo.toml` files. The launcher was built on Linux with `rust/launcher/release.py`.

The unit tests need neither Windows nor the game:

```sh
cd rust/xr_rs
cargo test --lib
```

## Where things are

| Folder | What |
|---|---|
| `rust/xr_rs/src` | the engine |
| `rust/engine` | the programs for the three renderers, built with cargo alone |
| `rust/launcher` | the launcher |
| `rust/xr_rs/oracle` | programs that compared the Rust with the old C++. Most need C++ that is only in the history, or in a private repository, and no longer build as they are |
| `gamedata` | scripts, configs and shaders that belong to the engine, mostly upstream's |
| `src` | the Visual Studio solution, the icon and version of the program, and the foreign libraries |
| `docs` | guides, and what was repaired |

Much of this translation was written with an AI, Claude.

## Credits

- **GSC Game World** made the X-Ray engine and S.T.A.L.K.E.R.
- **[demonized](https://github.com/themrdemonized)** and everybody who works on the Modded Exes. Their names are in [upstream's readme](docs/UPSTREAM-README.md) and in the history of this repository.
- **[OpenXRay](https://github.com/OpenXRay/xray-16)**, **[IX-Ray](https://github.com/ixray-team/ixray-1.6-stcop)** and the **Call of Chernobyl** team, on whose engines upstream builds.
- The **Anomaly** team, for the game.
- The authors of the libraries in [THIRD-PARTY.md](THIRD-PARTY.md).

## Licence

The engine is GSC Game World's, and [License.txt](License.txt) holds for it and for this translation: **no commercial use**, and the notice
stays with every copy. Libraries by others have their own licences, see [THIRD-PARTY.md](THIRD-PARTY.md).

This is a fan project. It has no connection to GSC Game World, the Anomaly team or upstream.
