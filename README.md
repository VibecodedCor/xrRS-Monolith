# xrRS-Monolith

The X-Ray Monolith engine of S.T.A.L.K.E.R. Anomaly, translated from C++ to Rust.

This is a fork of [themrdemonized/xray-monolith](https://github.com/themrdemonized/xray-monolith), the "Modded Exes" for Anomaly 1.5.3.
It is a translation of its release **2026.12.21**. None of the engine's own C++ is left: about 434,000 lines of Rust do its work. Libraries
by others, such as LuaJIT, OpenAL Soft and the upscalers, are still C and C++.

It is a program for the game, not the game. **You need your own copy of [Anomaly 1.5.3](https://www.moddb.com/mods/stalker-anomaly).**

> **This is an early test version.** It was tried in base Anomaly only. Install it into a copy of your game, and keep a copy of your saves.

## Install

1. Make a copy of your Anomaly 1.5.3 folder. This matters: the download overwrites files, and the copy is your way back.
2. Get the zip from [Releases](https://github.com/VibecodedCor/xrRS-Monolith/releases).
3. Unpack it into the copied folder, so that its `bin` and `gamedata` land on the ones that are there. Overwrite when asked.
4. In Anomaly's launcher, delete the shader cache once.
5. Start the game with **DX11**, and with **AVX** if that is the exe you got. The first start takes longer, because the shaders are compiled again.

You need 64-bit Windows 10 (1903) or newer, a DirectX 11 graphics card, and the latest
[Visual C++ Redistributable](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist).

To go back, use your original folder.

## What works, and what is not proven

Tests of this translation on one PC, in base Anomaly:

| | |
|---|---|
| **Seen working** | Main menu and all 61 settings pages, loading a save, walking, shooting, reloading, a fight between two groups, talking, the PDA, quick save and load, travelling from the Bar to Pripyat, quitting |
| **Big automatic test** | 14 of 23 steps passed |
| **Not confirmed yet** | The other 9 steps, see below |
| **Not tried** | GAMMA, Anguish and every other modpack |

**About the 9 steps.** Each has at least one check that did not get the result it expected, on the build before as well. It is not known yet
whether the engine or the test is at fault. So this is a list of what is not confirmed, not of known game-breaking errors, and any of it may
still have a fault: picking up a pistol, throwing bolts, the headlamp key, artefacts on the belt, the bag, upgrades, finishing a task, the burer,
driving, crashes of cars and helicopters, breaking boxes, campfires, changing the language, DLSS and FSR.

### Known problem

- The game can crash when a gun overheats during a long burst in first person. The cause is found, and the repair is planned for the next
  release. Until then, fire in shorter bursts and save often.

No speed was measured for this version, so nothing is promised about frames per second.

If the game crashes, the newest file in `appdata\logs` says what happened last.

## What is different from upstream 2026.12.21

The aim is the same game. These are the differences:

- **Gone:** the DX8, DX9 and DX10 renderers, and the old multiplayer modes (deathmatch, team deathmatch, artefact hunt, capture the artefact).
- **Repaired:** crashes and mistakes of the old engine that turned up during the translation, listed in [docs/engine-fixes.md](docs/engine-fixes.md).
- **Menu:** the basic video page has rows for DLSS and FSR. The upscalers are upstream's, and need the Screen Space Shaders mod.
- **Off:** a first version of ray tracing is in the program. It is switched off, has no place in the menu, and is not supported.

**Not in here yet:** upstream's update **2026.12.31**. Its commits are in the history of this fork, but its changes are not in these files.
They are to be translated for a later version.

Everything else that the Modded Exes offer (DLTX, DXML, the shader bus, script functions, console commands) is described in
[upstream's readme](docs/UPSTREAM-README.md), kept as it was for 2026.12.21, and in [docs](docs). Its parts about installing, building and other
renderers are about the C++ version.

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
