# A tour through the game that plays by itself

`bench_tour.script` makes the player use guns, grenades, items, windows, a car, a turret and a helicopter, and puts
anomalies, mutants and NPCs of several sides near them. So the pieces of the engine are asked that nobody
needs while the player only stands still. Together with the `-xr_rs_<name>_check` switches, Rust and C++ are
compared in all of that.

**Only for a test copy of base Anomaly 1.5.3**, started with a copy of a save:

1. Copy the script to `gamedata\scripts`.
2. Make the file `bench_tour.on` in `appdata`. Empty means everything; or it holds the names of the groups to run,
   for example `guns windows`. Without that file the script does nothing.
   Groups: guns, blasts, items, moves, windows, cards, video, zones, mutants, fights, car, drone, turret, helicopter,
   rain, sounds, village. Only if they are named: lights (stands still in fixed light, for pictures to be compared), screens (the same with inventory, map, scope and detector) and long (after village:
   25 minutes of only looking around, with the memory of the scripts once a minute), still (first of all 38 seconds of
   standing still, then the frame times), reload (at the end: saves as `bench_tour_saved`, loads that and goes on for ten
   seconds), night (the lamps at 23 o'clock), options (the page Visual > Basic, with two pictures),
   files (what the list of files says, lines with FILES, to be compared between two engines),
   devices (the sound started again, effects off and on, reverb under a roof and by hand, another output device and back)
   and the word short (fewer and shorter sounds).
3. Start the game with `-dbg` (the player can only be made invulnerable in debug mode), the check switches, and
   `-start server(<copy of a save>/single/alife/load) client(localhost)`. The player should stand outdoors, with some
   level ground ahead for the car.
4. Take the files away again: the script, `bench_tour.on`, `bench_tour.there` and `gamedata\meshes\bench_drone.ogf`.

It takes almost thirteen minutes on the first level and, after loading, a bit more than four on the second. It writes to the log:

    bench: step 12 of 221, guns: wpn_mp412 fired     before each step, so a crash can be placed
    bench:   58.3 frames a second                    in the step before, if that took two seconds or more
    bench: STEP FAILED ...                           the step's script stopped with an error
    bench: TOUR STOPPED ...                          the player died
    bench: tour done, 37 steps, 0 failed             once for each level

Each step has a fixed time; the longest wait 60 seconds. If no new step comes for a minute and a half, the game is stuck.

## Loading from the main menu

`-menu_first 10` together with `-start ...` shows the main menu for ten seconds and then does what `-start` asks for. Without
it the save is loaded before there is a menu. The time counts from when the menu is there, so after the logos
(`-nointro` skips them). The log says `* -menu_first: the main menu is up` and `* -menu_first: the game starts now`. It is part of
the engine (`x_ray.cpp`) and does not need the script.

## The second level

`village` is the last group. The script looks for the place on any other level with the most NPCs within 100 metres, writes
the level's name to `bench_tour.there` in appdata and goes there. When the game is up again the script finds the name,
empties the file and does its second list of steps: walking among them, talk and trade, a minute of only looking around, night,
twenty more NPCs, and a fight. For only that: `village` in `bench_tour.on`. The first `tour done` does not come then, because
the game leaves before it; the second one is the end.

**Changing the level saves the game.** The engine does that itself, as `<user> - autosave`. Only the group reload saves as well.

## What some groups need

* `car`: **kACCEL is gear up**, not gas. The first tour pressed it before kFWD; in the second gear a car that stands does not
  get its starter (`CCar::DriveForward`), so the engine stalled and the speed stayed 0.0. Now only kFWD starts it. `GetRPM` gives
  radians per second; the log has rounds a minute. In round 11 the car stood in the fourth gear at 5800 rpm. Either the wheels
  spun in place, or the gears chased each other: while a gear changes, the engine races to its full speed whatever the wheels do
  and gives them no power (`EngineDriveSpeed`), and a high rpm asks for the next gear. So kACCEL now comes last. The car is put
  where rays find the longest even way and faces along it, first drives at 3 m/s by `SetTargetSpeed`, then with kFWD
  alone. Every step also writes tilt, metres since the step before, friction of the wheels and how much is free ahead, and
  while it drives gear, rpm, torque, place and speed come ten times a second.
  Cameras without a key in the configuration get kF15 for a moment by console (`bind`, `unbind`).
* `cards`: Anomaly's inventory is a script, and the engine's own menu with the item cards (`-xr_rs_uiitems`) stays closed. For
  this group the script replaces `actor_menu_inventory.CUIActorMenu_OnMode_*` for a while, so that the engine's opens. The cursor
  first goes over the whole window. The engine tells `CUIActorMenu_OnItemFocusReceive` which item is below it, so the script learns
  where each kind is, writes that to the log and rests on them until their cards appear. Then it clicks: a right click,
  and double clicks that put on, use or trade. The same for trade, a dead body and, if there is a mechanic on the level
  (somebody whose profile is in `stalkers_upgrade_info.ltx`), for upgrades; `village` tries those again.
  **Dragging is not in it**: the engine asks the mouse itself whether its button is down (`iGetAsyncBtnState`), which no script
  can change. For that, somebody has to drag an item by hand.
* `video` shows three `.ogm` of the game, a small, a middle and the biggest one, as pictures in a window (`-xr_rs_video`).
* `drone`: a car flies if the user data of its model has the section `drone_definition`. No model of the base game has. The script
  writes a copy of the Niva's with that section to `gamedata\meshes` (that folder must exist). The test copy needs
  the section below. The drone's wheels are its rotors, so it looks odd.
  Lift and push go to the root bone (`drive_bones`): the engine pushes in the direction of that bone, so on the turning wheels
  the push went round with them and the drone stayed on the ground. The script writes the model anew in each game. It tilts and
  drifts, which is fine for a test; the last step waits up to 20 seconds for the ground.
* **Glows** (`-xr_rs_glow`) exist only in the R1 renderer. No script can reach them in the others: for them start
  the DX8 program with `items village` in `bench_tour.on`; lamps and torches glow there.

Sections for the test copy, in `gamedata\configs\mod_system_bench_tour.ltx`:

    [bench_bottle]:vodka
    class = II_BOTTL

    [bench_drone]:veh_niva
    visual = bench_drone
    control_ele_force = 4
    control_pit_force = 5
    control_rol_force = 5
    control_yaw_force = 90
    damping_velocity = 3
    damping_rotation = 60, 60, 60

## What was checked

The scripts of the base game are not in this repository. The exports used were read in the engine's sources, and all steps
were run against stand-ins for them in plain Lua 5.1, which finds typing mistakes and nothing more. Names that only the base
game has (`actor_menu_inventory`, `ui_wpn_params`, the sections of items and squads) are looked up before they are used, or make
the step fail with a line in the log.
