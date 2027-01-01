# xrRS-Monolith

The X-Ray Monolith engine of S.T.A.L.K.E.R. Anomaly, translated from C++ to Rust.

This is a fork of [themrdemonized/xray-monolith](https://github.com/themrdemonized/xray-monolith), the "Modded Exes" for Anomaly 1.5.3.
It is a translation of its release **2026.12.31**. None of the engine's own C++ is left: about 438,000 lines of Rust do its work. Libraries
by others, such as LuaJIT, OpenAL Soft and the upscalers, are still C and C++.

It is a program for the game, not the game. **You need your own copy of [Anomaly 1.5.3](https://www.moddb.com/mods/stalker-anomaly).**

> **This is an early test version.** It was tried in base Anomaly only. Install it into a copy of your game, and keep a copy of your saves.

## Install

**You need:** Anomaly 1.5.3, 64-bit Windows 10 (1903) or newer, a DirectX 11 graphics card, a processor with AVX, and the latest
[Visual C++ Redistributable](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist).

Get the newest `xrRS-Monolith-….zip` from [Releases](https://github.com/VibecodedCor/xrRS-Monolith/releases), not one of the "Source code" files, and
unpack it somewhere. Inside are:

| Folder | What it is |
|---|---|
| `bin` | the engine |
| `gamedata` | the scripts, configs and shaders that the engine needs |
| `xrRS-Monolith` | readme and licences, not needed to play |

Then follow **one** of the two guides:

- [Normal install](#normal-install), if you play Anomaly without a mod manager
- [Install with Mod Organizer 2](#install-with-mod-organizer-2), if your mods or your modpack are in MO2

### Normal install

1. **Copy your whole Anomaly folder.** Install into the copy and keep the original. It is your way back.
2. **Copy `bin` and `gamedata`** from the zip into the copied Anomaly folder, next to the launcher. Say yes when Windows asks to replace files.
3. **Open Anomaly's launcher** in that folder and delete the shader cache once.
4. **Choose DX11, tick AVX, and play.** The first start takes longer, because the shaders are compiled again.

**To go back,** play from your original folder.

### Install with Mod Organizer 2

> **Do not use it in GAMMA yet:** the engine crashed there while loading, and that is not repaired. Anguish and other modpacks are not tested with it.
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
8. **Start DX11 with AVX from MO2.** The first start takes longer, because the shaders are compiled again.

Do not put `xrRS-Monolith` at the bottom of the list: its plain shaders would replace those of your shader mods.

**To go back,** choose your old profile in MO2, put your backup of `bin` back, and delete the shader cache again.

## What is different from upstream 2026.12.31

The aim is the same game. These are the differences:

- **Gone:** the DX8, DX9 and DX10 renderers, and the old multiplayer modes (deathmatch, team deathmatch, artefact hunt, capture the artefact).
- **Repaired:** crashes and mistakes of the old engine that turned up during the translation, listed in [docs/engine-fixes.md](docs/engine-fixes.md).
- **Menu:** the basic video page has rows for DLSS and FSR. The upscalers are upstream's, and need the Screen Space Shaders mod.
- **Intro:** a 19 second film of this engine plays before the main menu. Esc skips it, and the launch option `-skiplogo` turns it off. A mod with its own intro
  keeps that one.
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

The exe in the releases was built with Visual Studio 2026 18.13.2 (MSVC 14.52.37025), Windows SDK 10.0.26100.0 and Rust 1.100.1, with
`CARGO_PROFILE_RELEASE_CODEGEN_UNITS=256`, `CARGO_PROFILE_RELEASE_LTO=off` and `CARGO_PROFILE_RELEASE_INCREMENTAL=true`. Without these three the
compiler takes longer and optimises more, but such an exe has not been played yet.

The unit tests need neither Windows nor the game:

```sh
cd rust/xr_rs
cargo test --lib
```

## Where things are

| Folder | What |
|---|---|
| `rust/xr_rs/src` | the engine |
| `rust/engine` | the program, built with cargo alone; not the usual way yet |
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
