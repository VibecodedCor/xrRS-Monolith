//! Looks for sound files that the engine's decoder in Rust (`xr_rs::sound::vorbis`) does not play.
//!
//!     xrogg [-j <threads>] <folder or archive>...
//!
//! Opens every `.ogg` in the folders, their subfolders and the `.db` archives there, and decodes it
//! to the end. Only reads, writes nothing but its report. With one thread, which is what it takes
//! without `-j`, it can run beside other work.
//!
//! The report lists the files by kind: first those that would be silent in the game, then those
//! that play with a fault, which libvorbis would have too.

use std::collections::BTreeMap;
use std::panic::catch_unwind;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::Instant;

use xr_rs::archive::Archive;
use xr_rs::sound::engine::files::RATE;
use xr_rs::sound::source::{Comment, Params};
use xr_rs::sound::vorbis::{chain::Sound, Fault, HOLE, Odd};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Finding {
    // Silent in the game
    Crash,
    Refused(Odd),
    NoSound,
    Rate,
    // Not to be read at all
    Unreadable,
    // Played, but
    Broken,
    Short,
    CommentCut,
}

impl Finding {
    fn text(self) -> &'static str {
        match self {
            Finding::Crash => "SILENT: the decoder stops with an error of its own (please report)",
            Finding::Refused(Odd::TooLong) => "SILENT: 2 GB or more; libvorbis read it",
            Finding::Refused(Odd::SeveralSounds) => "SILENT: two sets of headers",
            Finding::Refused(Odd::Floor0) => "SILENT: from before Vorbis 1.0 (floor 0); libvorbis read it",
            Finding::Refused(Odd::Headers) => "SILENT: headers that no encoder writes; libvorbis read it or hung",
            Finding::Refused(Odd::NoEnd) => "SILENT: no end of the sound; libvorbis hung",
            Finding::NoSound => "SILENT: no Ogg Vorbis sound; nor for libvorbis",
            Finding::Rate => "not 44100 samples a second; silent with -xr_rs_snd_44100_only, as in the C++",
            Finding::Unreadable => "COULD NOT BE READ from the disk or the archive",
            Finding::Broken => "plays with gaps: damaged inside; so it did with libvorbis",
            Finding::Short => "plays, but has fewer samples than it says; so it did with libvorbis",
            Finding::CommentCut => "plays, but the game's own data in the file is cut off",
        }
    }
}

struct Report {
    found: BTreeMap<Finding, Vec<String>>,
    files: u64,
    seconds: f64,
}

fn is_archive(path: &Path) -> bool {
    // gamedata.db0, sounds.db_mod, x.xdb1
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        let e = e.to_ascii_lowercase();
        e.starts_with("db") || e.starts_with("xdb")
    })
}

fn is_sound(name: &[u8]) -> bool {
    name.len() >= 4 && name[name.len() - 4..].eq_ignore_ascii_case(b".ogg")
}

/// Opens and decodes. The findings, how many seconds were decoded, and what to put behind the name.
fn examine(data: &[u8]) -> (Vec<Finding>, f64, String) {
    let mut file = match Sound::open(data) {
        Ok(file) => file,
        Err(Fault::Bad) => return (vec![Finding::NoSound], 0.0, String::new()),
        Err(Fault::Unknown(kind)) => return (vec![Finding::Refused(kind)], 0.0, String::new()),
    };
    let (mut findings, mut detail) = (Vec::new(), String::new());
    let (channels, rate) = (file.info().channels as i64, file.info().rate);
    if rate != RATE {
        findings.push(Finding::Rate);
    }
    let comments = file.comments();
    if comments.count != 0 {
        if Params::default().read_comment(&comments.first) == Comment::Truncated {
            findings.push(Finding::CommentCut);
            detail = format!(" ({} bytes: {:02x?})", comments.first.len(), &comments.first[..comments.first.len().min(24)]);
        }
    }
    let mut out = vec![0; 1 << 16];
    let (mut bytes, mut faults) = (0i64, 0);
    loop {
        match file.read(&mut out) {
            0 => break,
            got if got > 0 => bytes += got as i64,
            HOLE if faults < 100_000 => faults += 1,
            _ => {
                faults += 1;
                break;
            }
        }
    }
    let samples = bytes / (2 * channels.max(1));
    if faults != 0 {
        findings.push(Finding::Broken);
    } else if samples < file.total() {
        findings.push(Finding::Short);
    }
    (findings, samples as f64 / rate.max(1) as f64, detail)
}

/// All sounds and archives below `path`, or `path` itself. Links to folders are not followed.
fn collect(path: &Path, found: &mut Vec<PathBuf>, bad: &mut Vec<String>) {
    let is_dir = std::fs::metadata(path).map(|m| m.is_dir());
    match is_dir {
        Ok(false) => found.push(path.to_path_buf()),
        Ok(true) => match std::fs::read_dir(path) {
            Ok(entries) => {
                for entry in entries.flatten() {
                    let path = entry.path();
                    match entry.file_type() {
                        Ok(t) if t.is_dir() => collect(&path, found, bad),
                        Ok(_) if is_archive(&path) || is_sound(path.to_string_lossy().as_bytes()) => found.push(path),
                        _ => {}
                    }
                }
            }
            Err(e) => bad.push(format!("{}: {e}", path.display())),
        },
        Err(e) => bad.push(format!("{}: {e}", path.display())),
    }
}

fn note(report: &Mutex<Report>, name: String, data: &[u8]) {
    let (findings, seconds, detail) = catch_unwind(|| examine(data)).unwrap_or((vec![Finding::Crash], 0.0, String::new()));
    let mut report = report.lock().unwrap();
    report.files += 1;
    report.seconds += seconds;
    for finding in findings {
        report.found.entry(finding).or_default().push(if finding == Finding::CommentCut { format!("{name}{detail}") } else { name.clone() });
    }
}

fn unreadable(report: &Mutex<Report>, what: String) {
    report.lock().unwrap().found.entry(Finding::Unreadable).or_default().push(what);
}

fn read_one(path: &Path, report: &Mutex<Report>) {
    if !is_archive(path) {
        match std::fs::read(path) {
            Ok(data) => note(report, path.display().to_string(), &data),
            Err(e) => unreadable(report, format!("{}: {e}", path.display())),
        }
        return;
    }
    let mut archive = match Archive::open(path) {
        Ok(archive) => archive,
        Err(e) => return unreadable(report, format!("{}: {e}", path.display())),
    };
    for entry in archive.entries.clone().iter().filter(|e| is_sound(&e.name)) {
        let name = format!("{} > {}", path.display(), entry.name_lossy());
        match archive.read(entry) {
            Ok(data) => note(report, name, &data),
            Err(e) => unreadable(report, format!("{name}: {e}")),
        }
    }
}

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut threads = 1;
    if args.first().is_some_and(|a| a == "-j") && args.len() >= 2 {
        threads = args[1].parse().unwrap_or(0);
        args.drain(..2);
    }
    if args.is_empty() || threads == 0 {
        eprintln!("usage: xrogg [-j <threads>] <folder or archive>...");
        return ExitCode::from(2);
    }

    let start = Instant::now();
    let (mut paths, mut bad) = (Vec::new(), Vec::new());
    for path in &args {
        collect(Path::new(path), &mut paths, &mut bad);
    }
    paths.sort();
    paths.dedup();
    let report = Mutex::new(Report { found: BTreeMap::new(), files: 0, seconds: 0.0 });
    for what in bad {
        unreadable(&report, what);
    }
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some(path) = paths.get(next.fetch_add(1, Relaxed)) {
                    read_one(path, &report);
                }
            });
        }
    });

    let mut report = report.into_inner().unwrap();
    for (finding, names) in &mut report.found {
        names.sort();
        println!("{}: {}", finding.text(), names.len());
        for name in names {
            println!("    {name}");
        }
    }
    let archives = paths.iter().filter(|p| is_archive(p)).count();
    println!(
        "{} sounds, {} archives, {:.1} hours of sound decoded in {:.0} seconds",
        report.files,
        archives,
        report.seconds / 3600.0,
        start.elapsed().as_secs_f64()
    );
    ExitCode::SUCCESS
}
