# Demonized's 2026.12.31 in the Rust engine

What changed between the base of this engine (2026.12.21, `1ff278a7`) and themrdemonized's tag 2026.12.31 (`43e41e90`), and what
became of it here. Each fix was read in the C++ and looked for in the Rust: where Rust had the same fault, it was repaired; where
it did not, nothing was done. Checked with the unit tests and a check of the Windows build. Played in a game test on one PC, in base Anomaly.

## Taken over

| Area | What | Where in Rust |
|---|---|---|
| Weapons | the rate of fire does not depend on the frames (#993), saved fire modes that are gone (#1044), parents that are no inventory owner (#1047), `shell_scale` on held things (#963), attached things of a hand item (#1027) | `weapon.rs`, `items` |
| Motions | additive motions and the other helpers for scripts (#973), motions made by procedure (#1020) | `scripts/added_motions.rs`, `items/on_screen.rs`, `graphics/skin.rs` |
| Physics | the first contact on a slope (#1030), two more ways to keep the camera out of walls (#819) | `physics` |
| Saves and levels | a save is written beside the old one and checked (#995), saving before a level change (#1033), vertices that are not there (#1042), ways off the mesh (#1009) | `alife`, `navigation` |
| Stalkers and mutants | #938, #978, #1008, #1031, #1036, #1039, #1041 | `stalkers`, `mutants`, `alive` |
| Scripts | hud calls (#994), satiety (#1034), registering twice (#979), the line that the window of a script error points to (#991), bounds of packets (#1007), lengths in `lmarshal` (#1005, in the C library), a demo's heading (#1035) | `scripts`, `file_system`, `net_packet.rs` |
| Interface | size of the cursor (#925), the PDA's other layouts (#934), a mark that is there already (#1029), what the player looks at when it goes (#1028), names of keys (#977), tips of the loading screen (#939) | `interface`, `input`, `loading_screen` |
| Weather | lightning from scripts and flashes in the clouds (#941, #1032) | `thunderbolt.rs`, `graphics/outdoors` |
| Configs | repeated includes of an XML (#1017), names before attributes in DXML (#982, script) | `text_and_console/xml_files.rs`, `gamedata` |
| Drawing | sky, reflected lights, sun shafts, stray grass (#1000, #1001), marks on characters (#1024), formats of screenshots and textures that load (#985), models used by several threads (#996), large objects far away (after #683) | `graphics` |
| Little memory on the card | a budget for textures and a sky that loads without a stop (#1026) | `graphics/texture_budget.rs`, `graphics/outdoors/sky.rs` |
| Grass | groups behind walls are left out together (`r__detail_hom_groups`), order of the tests, places that load late, `r2_detail_instancing_buffer_size` | `graphics/detail.rs`, `detail_draw.rs` |
| Bent grass | the picture keeps what it began with (`CaptureGrassBenders`). Unlike the C++, "before" is that of the last picture, so moving grass still tells the shaders that it moves | `grass.rs`, `engine_device/frame.rs` |
| Statistics | `rs_stats` counts shadow maps apart | `graphics/backend.rs`, `stats.rs` |
| Game files | scripts, texts and shaders of the update | `gamedata` |

## Not needed: Rust did not have the fault

- Core: the check of `CreateFileMapping` (#1011), freeing the DLTX tables (#1022), the lock of `FS_Path` (#1006), locks of the log and
  of shared strings, patterns of the unlocalizer (#1013), statistics of the memory.
- Lua's cleanup beside the drawing: the update works out how many steps fit into a picture. `script_memory.rs` already takes small
  steps, stops when the drawing ends, and rests between rounds.
- `level.add_call`: calls that go while they run, and calls without a condition or an action (#1037, #1038).
- Subfolders in lists of files, but for saved games, as in the C++ (#1003), and a line when an object loses its scripts (#980).
- Enabling the memory of someone dead (#1040), reporting a way that failed (#1043), the saved scope (#1046), the alias of a hand sound
  (#1004), the animators of movement and script layers (#1012), particles that wait at the end of a level (#1014).
- Drawing: leaks at `vid_restart`, the slot of an evicted light (#1019), the wire crosshair (#974), claims on textures that load,
  the store of motions, the state of the particle workers.
- Scripts and projects that build the C++ and LuaJIT (#998).

## Drawing on several threads (#976), designed anew

Not carried over from the C++. With `r2_mt_render 1` (off by default) other threads write down with deferred
contexts of Direct3D 11 what is drawn of the level, and the thread that draws executes it where it would have drawn it itself.

- `graphics/backend/recorder.rs`: a thread with a recorder has its own state of the graphics card, so all that draws works there as
  it is: `Renderer::game()` is the recorder's. It has its own buffers of numbers for every shader, its own samplers and states, and
  copies of the camera and of what shaders are told. The context of the game is put back by Direct3D after each list.
- `graphics/scene/shares.rs`: only buildings, terrain and trees whose textures are loaded and are no films. The rest stays with the
  thread that draws, as does a share for which Direct3D refuses something.
- `graphics/renderer/recording.rs`: the maps of the sun (`r2_mt_render_sun_task`), those of lamps (`r2_mt_render_lights`) with two
  threads, and the picture (`r2_mt_render_static`, `r2_mt_render_static_workers`) while the drawing thread draws the things.

Measured in the game on one PC, 1920x1080, average frames a second off and on: village at night 353 and 394, open
country 358 and 416, Dead City 452 and 514, Red Forest 256 and 320, laboratory X18 393 and 384. The maps of lamps alone gained nothing,
so that part is off by default. Not tested: other graphics cards, exclusive full screen, long sessions, mods.

## Left for later

- Grass, moving things and light on other threads. The options for these (`r2_mt_render_details` and so on) do not exist here, and the
  options menu leaves their rows out.
- Keeping the grass near a lamp for all six sides of its shadow map, and finding the nearest places of grass faster. Both change only
  the speed. The first belongs to the step above.
