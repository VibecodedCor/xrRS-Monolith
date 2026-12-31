#!/bin/sh
# trim.sh <copy of the crate>: leaves in it only what this rig uses, so that a mistake is built in seconds.
cd "$1/src"
printf 'pub mod %s;\n' cdb collector core_code engine_settings file_system frame_numbers frustum graphics intersect lzhuf math num text_and_console > lib.rs
printf '#[no_mangle]\npub extern "C" fn xr_rs_abi_version() -> u32 {\n    0\n}\n' >> lib.rs
only() { sed -i "/mod \($2\);/!{/^\(pub \|\)mod [a-z_0-9]*;/d}" "$1/mod.rs"; } # <folder> <modules>
only core_code 'stream'
echo 'pub mod game;' > file_system/mod.rs
only graphics 'hom\|occ_raster\|sector\|settings'
only text_and_console 'settings'
sed -i 's/, crate::game_settings::ALL/, \&[]/; /^pub use super::console_ffi::execute;/d' text_and_console/settings.rs
