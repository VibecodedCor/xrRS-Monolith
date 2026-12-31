//! Lists and unpacks X-Ray `.db` archives.
//!
//!     xrdb list <archive>
//!     xrdb unpack <archive> <folder>
//!     xrdb verify <archive>      unpacks everything in memory and checks each
//!                                file against its checksum; writes nothing

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use xr_rs::archive::{Archive, Entry};

fn usage() -> ExitCode {
    eprintln!("usage: xrdb list <archive> | unpack <archive> <folder> | verify <archive>");
    ExitCode::from(2)
}

/// Turns an archive path into a safe relative path: no drive, no `..`.
fn safe_path(entry: &Entry) -> Option<PathBuf> {
    let mut path = PathBuf::new();
    for part in entry.name_lossy().split(['\\', '/']) {
        match part {
            "" | "." => {}
            ".." => return None,
            p if p.contains(':') => return None,
            p => path.push(p),
        }
    }
    (!path.as_os_str().is_empty()).then_some(path)
}

fn run(args: &[String]) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let (cmd, archive) = match args {
        [cmd, archive, ..] => (cmd.as_str(), archive),
        _ => return Ok(usage()),
    };
    let mut a = Archive::open(archive)?;
    match (cmd, args.get(2)) {
        ("list", None) => {
            // Written through one handle so a closed pipe (`xrdb list x | head`) ends quietly.
            let stdout = std::io::stdout();
            let mut out = std::io::BufWriter::new(stdout.lock());
            let mut list = || -> std::io::Result<()> {
                if let Some(ep) = a.entry_point() {
                    writeln!(out, "# entry_point = {ep}")?;
                }
                for e in &a.entries {
                    writeln!(out, "{:>10} {:>10} {:08x} {}", e.size_real, e.size_compressed, e.crc, e.name_lossy())?;
                }
                writeln!(out, "# {} entries", a.entries.len())?;
                out.flush()
            };
            match list() {
                Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {}
                other => other?,
            }
        }
        ("verify", None) => {
            let (mut files, mut bytes) = (0u64, 0u64);
            for e in a.entries.clone() {
                let data = a.read_checked(&e).map_err(|err| format!("{}: {err}", e.name_lossy()))?;
                files += 1;
                bytes += data.len() as u64;
            }
            println!("ok: {files} entries, {bytes} bytes unpacked, all checksums match");
        }
        ("unpack", Some(dir)) => {
            let dir = Path::new(dir);
            let (mut files, mut skipped) = (0u64, 0u64);
            for e in a.entries.clone() {
                let Some(rel) = safe_path(&e) else {
                    skipped += 1;
                    continue;
                };
                let target = dir.join(rel);
                // An entry with no data and a name ending in a separator is a folder.
                if e.size_real == 0 && matches!(e.name.last(), Some(b'\\' | b'/')) {
                    std::fs::create_dir_all(&target)?;
                    continue;
                }
                let data = a.read(&e).map_err(|err| format!("{}: {err}", e.name_lossy()))?;
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&target, data)?;
                files += 1;
            }
            println!("unpacked {files} files, skipped {skipped} unsafe names");
        }
        _ => return Ok(usage()),
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("xrdb: {e}");
            ExitCode::FAILURE
        }
    }
}
