# Other people's work in this repository

The engine itself is GSC Game World's, see [License.txt](License.txt): no commercial use, and the notice stays.
The texts below are in [rust/xr_rs/THIRD-PARTY](rust/xr_rs/THIRD-PARTY) unless another place is named.

## Libraries that the program links or loads

| Library | Where | Licence |
|---|---|---|
| LuaJIT | `src/3rd party/luajit-2` | MIT, `LUAJIT-LICENSE.txt` |
| Lua extensions (LuaFileSystem, LuaSocket, lua-marshal, LuaPanda and others) | `src/3rd party/lua-extensions` | their own, at the top of the files |
| Dear ImGui 1.91.8 | `src/3rd party/imgui` | MIT, `IMGUI-LICENSE.txt` |
| ImPlot | `src/3rd party/implot` | MIT, `IMPLOT-LICENSE.txt` |
| OpenAL Soft 1.23.1 | `src/3rd party/OpenAL-new`, `sdk/binaries/soft_oal.dll` | LGPL 2 or later, `OPENAL-SOFT-COPYING.txt`, parts BSD, `OPENAL-SOFT-BSD-3Clause.txt` |
| AMD FidelityFX (FSR 3) | `src/3rd party/FidelityFX-SDK-release-FSR3` | MIT, `FIDELITYFX-LICENSE.txt` |
| NVIDIA Streamline 2.11.1 | `src/3rd party/streamline-sdk-v2.11.1`, `src/lib/sl.*.dll` | MIT, `STREAMLINE-LICENSE.txt`; more in the SDK's folder |
| NVIDIA DLSS | `src/lib/nvngx_dlss.dll` | proprietary, `NVIDIA-DLSS-LICENSE.txt`; not under License.txt |
| Discord Game SDK | `sdk/binaries/discord_game_sdk.dll` | proprietary, Discord's developer terms |
| Rust crates `windows` (DirectX 12, Vulkan), `ash` and `libloading` (Vulkan only) | fetched by cargo | MIT, ISC, `RUST-CRATES.txt` |
| Direct3D import libraries and D3DX11 | `sdk/libraries/x64` | Microsoft |

This software contains source code provided by NVIDIA Corporation. It uses NVIDIA DLSS.

The source of OpenAL Soft is in this repository, <https://github.com/VibecodedCor/xrRS-Monolith>, under `src/3rd party/OpenAL-new`,
and at <https://github.com/kcat/openal-soft>.

## Work that was translated into Rust

| Work | Now in | Licence |
|---|---|---|
| Open Dynamics Engine, Russell L. Smith | `rust/xr_rs/src/physics/ode` | BSD, `ODE-LICENSE-BSD.txt` |
| IKAN, University of Pennsylvania | `rust/xr_rs/src/ikan` | **education, research and non-profit use only**, `IKAN-LICENSE.txt` |
| luabind, Daniel Wallin and Arvid Norberg | `rust/xr_rs/src/scripts` | MIT, `LUABIND-LICENSE.txt` |
| Ogg, Vorbis and Theora, Xiph.Org | `rust/xr_rs/src/sound`, `rust/xr_rs/src/films` | BSD, `XIPH-NOTICE.txt` |
| LZHUF, Haruyasu Yoshizaki and Haruhiko Okumura, 1988 | `rust/xr_rs/src/lzhuf.rs` | the engine's file named no terms |

LZO1X data is read and written by code of our own (`lzo1x.rs`, `lzo1x_pack.rs`), made from the
[description of the format](https://github.com/torvalds/linux/blob/v6.6/Documentation/staging/lzo.rst). There is no code of the LZO library here.

## The launcher

`xrRS-Launcher.exe` (`rust/launcher`) is made with egui and other Rust crates and has the font Chivo Mono (SIL OFL 1.1) in it. All their texts are in
[rust/launcher/THIRD-PARTY-LICENSES.txt](rust/launcher/THIRD-PARTY-LICENSES.txt), in the zip as `xrRS-Monolith/LAUNCHER-THIRD-PARTY-LICENSES.txt`.

## Fonts inside the engine

Hack (MIT and Bitstream Vera licence) and Font Awesome Free 6 (SIL OFL 1.1, `FONT-AWESOME-LICENSE.txt`), in `rust/xr_rs/src/editor`.
