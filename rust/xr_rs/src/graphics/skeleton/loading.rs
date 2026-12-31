//! What a model with bones needs from its file, beside its parts: the model for far away, settings, the bones, and the files
//! with its motions. Ported from `LoadBones` in `SkeletonCustom.cpp` and `SkeletonAnimated.cpp`, and `load_partition` in
//! `src/xrEngine/SkeletonMotions.cpp`.

use super::body::Body;
use super::{find, open, Problem, Skeleton, NONE};
use crate::configs::Config;
use crate::core_code::stream::Reader;
use crate::file_system::game;
use crate::graphics::animation::moves::Moves;
use crate::graphics::animation::plays::MAX_PARTS;
use crate::graphics::animation::store::{self, MotionSet};
use crate::graphics::model::{host, kind, Visual};
use crate::graphics::model_pool;
use crate::text_and_console::settings::say;
use std::collections::BTreeSet;
use std::ffi::{CStr, CString};
use std::ptr::null_mut;
use std::sync::Arc;

// `OGF_Chuncks`
const MOTIONS_IN: u32 = 19;
const SETTINGS: u32 = 17;
const FAR_MODEL: u32 = 23;
const MOTIONS_IN_LIST: u32 = 24;

/// `MAX_ANIM_SLOT`
const MOST_FILES: usize = 48;
/// `string_path`
const PATH: u32 = 520;

/// Reads all of it. The parts of the model are there already.
///
/// # Safety
/// `v` is new, and `data` is its file.
pub(in crate::graphics) unsafe fn load(v: *mut Visual, data: &[u8]) {
    let name = (*v).name_or_nothing().to_owned();
    if let Some(text) = open(data, FAR_MODEL) {
        let file = text.reader().any_string_buf(PATH).map(<[u8]>::to_vec).expect("Dest string less than needed.");
        (*v).far_model = model_pool::far_model(&CString::new(file).unwrap_or_default());
    }
    let settings = open(data, SETTINGS).map_or(null_mut(), |text| (host().settings)(text.data().as_ptr(), text.data().len() as u32));

    let shown = name.to_string_lossy();
    let (skeleton, is_damaged) = super::load(data).unwrap_or_else(|problem| match problem {
        Problem::NoNames => panic!("Model '{shown}' has no bones"),
        Problem::LongName => panic!("Model '{shown}': the name of a bone is too long"),
        Problem::TwoRoots => panic!("Model '{shown}' has two bones without a parent"),
        Problem::NoParent => panic!("Model '{shown}': the parent of a bone is missing"),
        Problem::NoRoot => panic!("Model '{shown}' has no bone without a parent"),
    });
    if is_damaged {
        say(format!("! Model '{shown}': its file ends too early, or says nothing about the joints. The bones it does not describe stay at rest."));
    }
    // Things that break do so between their parts.
    if Visual::dress(v, &skeleton) {
        say(format!("! ERROR: Invalid breakable object: '{shown}'"));
    }
    let moves = ((*v).kind == kind::MOVING_BONES).then(|| Arc::new(load_moves(&name, data, &skeleton)));
    (*v).bones = Body::of_file(v, Arc::new(skeleton), moves, settings);
}

// ---- motions

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The files with motions that the model names, or its own. Those that are read already are only looked up.
fn load_moves(name: &CStr, data: &[u8], skeleton: &Skeleton) -> Moves {
    // SAFETY: it only says what the game does now.
    let hands = unsafe { (host().hands)() };
    let of_whom = || format!("section '{}'\nmodel '{}'", text(hands.section()), name.to_string_lossy());
    let files = game::files();
    let mut sets = Vec::new();
    let mut add = |file: &[u8]| {
        let c_file = CString::new(file).unwrap_or_default();
        let Some(path) = files.find(&[c"$level$", c"$game_meshes$"], file) else { panic!("Can't find motion file '{}'\n{}", text(file), of_whom()) };
        let set = store::known(&c_file).or_else(|| {
            let data = files.open(&path).unwrap_or_else(|| panic!("Can't open motion file '{}'\n{}", text(file), of_whom()));
            read(&c_file, &data, skeleton)
        });
        match set {
            Some(set) => sets.push(set),
            // Not for a model with these bones
            None => say(format!("! error in model [{}]. Unable to load motion file '{}', section '{}'.", name.to_string_lossy(), text(file), text(hands.section()))),
        }
    };
    // One of them, or all in a folder
    let mut add_named = |name: &[u8]| {
        let mut more = BTreeSet::new();
        let has = |what: &[u8]| name.windows(what.len()).any(|w| w == what);
        if has(b"\\*.omf") {
            for folder in [&b"$game_meshes$"[..], b"$level$"] {
                more.extend(files.list(folder, name));
            }
        } else {
            add(&[name, b".omf"].concat());
            // Those that mods add for stalkers
            if [name, b".omf"].concat().windows(21).any(|w| w == b"stalker_animation.omf") {
                more.extend(files.list(b"$game_meshes$", b"actors\\modded_stalker_animations\\*.omf"));
            }
        }
        more.iter().for_each(|file| add(file));
    };

    let too_long = "Dest string less than needed.";
    let mut r = Reader::new(data).expect("a model that was read before");
    if r.find_chunk(MOTIONS_IN).is_some_and(|found| found.size != 0) {
        let list = CString::new(r.any_string_z_buf(PATH).expect(too_long)).unwrap_or_default();
        let items = crate::core_code::text::items(&list, b',');
        assert!(items.len() < MOST_FILES, "{}", of_whom());
        items.iter().for_each(|item| add_named(item));
    } else if r.find_chunk(MOTIONS_IN_LIST).is_some_and(|found| found.size != 0) {
        for _ in 0..r.any_u32() {
            add_named(r.any_string_z_buf(PATH).expect(too_long));
        }
    } else {
        let own = CString::new([name.to_bytes(), b".ogf"].concat()).unwrap_or_default();
        sets.extend(store::known(&own).or_else(|| read(&own, data, skeleton)));
    }
    assert!(!sets.is_empty(), "{}", of_whom());
    take_parts(&sets[0], name, skeleton, hands.share_parts);
    Moves::new(sets.into(), skeleton)
}

/// `read_motions`. `None` if the file is not for a model with these bones.
fn read(path: &CStr, data: &[u8], skeleton: &Skeleton) -> Option<Arc<MotionSet>> {
    use crate::graphics::motion_file::{Damage, Problem};
    let file = path.to_string_lossy();
    match store::read(path, data, skeleton) {
        Ok((set, damage)) => {
            if let Some(damage) = damage {
                let harm = match damage {
                    Damage::EndsEarly => "it ends too early. What is missing is not there or does not move",
                    Damage::ManyParts => "it has too many parts of the body. Only the first 6 are used",
                    Damage::BadBone => "it has more bones than the model. They are left out",
                    Damage::LongName => "a name in it is too long and was cut",
                    Damage::ManyMotions => "it has too many motions. Only the first 65536 are used",
                    Damage::NoCount => "it does not say how many motions it has, so it has none",
                };
                say(format!("! Motion file '{file}': {harm}."));
            }
            Some(set)
        }
        Err(Problem::TooOld) => panic!("Old skinned model version unsupported! ({file})"),
        Err(Problem::TooNew) => panic!("Invalid OGF/OMF version: {file}"),
        Err(Problem::BadCount) => panic!("Motion file '{file}' does not say how many motions it has"),
        Err(Problem::NoMotion) => panic!("Motion file '{file}': one of its motions is missing"),
        Err(Problem::Unfit) => None,
    }
}

/// `load_partition`: takes the parts of the body from the text file beside the model, if it has one. All hands may have one file
/// (`share_parts`), so that all have five parts.
fn take_parts(motions: &MotionSet, model: &CStr, skeleton: &Skeleton, share_parts: bool) {
    let file = if share_parts {
        b"anomaly_weapons\\hands\\bone_parts.ltx".to_vec()
    } else {
        let model = model.to_bytes();
        let end = model.iter().rposition(|&c| c == b'.').unwrap_or(model.len());
        [&model[..end], b".ltx"].concat()
    };
    let config = Config::of_file(&game::files().path_in(c"$game_meshes$", &file));
    for part in 0..MAX_PARTS {
        // Older models can have fewer.
        let Some(section) = config.section(format!("part_{part}").as_bytes()).filter(|section| section.count != 0) else { continue };
        let mut name = None;
        let mut bones = Vec::new();
        for line in section.lines() {
            if line.first.text() == b"partition_name" {
                name = Some(CString::new(line.second.text()).unwrap_or_default());
            } else {
                bones.push(find(&skeleton.names, &[line.first.text(), b"\0"].concat()).unwrap_or(NONE).into());
            }
        }
        motions.set_part(part, name.as_deref(), &bones);
    }
}
