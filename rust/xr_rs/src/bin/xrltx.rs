//! Reads X-Ray config (`.ltx`) files the way the game does, mod files included.
//!
//!     xrltx show <gamedata folder> <config> [section [key]]
//!         prints the final sections after every #include and every mod_*.ltx was applied,
//!         with the file each line came from
//!
//!     xrltx dump <gamedata folder> <config>
//!         the same result in the exact text form the test rig compares
//!
//!     xrltx cases <cases folder> <output folder> <path prefix>
//!         test-rig mode: loads every case folder and writes one dump per case
//!         (see rust/xr_rs/oracle/ltx); set XRLTX_REASONS to list why files were not loaded
//!
//! `<config>` is the path below the gamedata folder, for example `configs\system.ltx`.

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

use xr_rs::ltx::{self, DirFs, Host, Ltx, Options};

/// Drive and folder the game folder is shown under. Only the folder below it matters.
const PREFIX: &[u8] = b"x:\\";

fn usage() -> ExitCode {
    eprintln!(
        "usage: xrltx show <gamedata folder> <config> [section [key]]\n       xrltx dump <gamedata folder> <config>\n       xrltx cases <cases folder> <output folder> <path prefix>"
    );
    ExitCode::from(2)
}

/// Quoted text with every byte outside plain ASCII written as `\xNN`.
fn esc(out: &mut Vec<u8>, s: Option<&[u8]>) {
    let Some(s) = s else {
        out.extend_from_slice(b"<null>");
        return;
    };
    out.push(b'"');
    for &c in s {
        if !(32..127).contains(&c) || c == b'"' || c == b'\\' {
            out.extend_from_slice(format!("\\x{c:02x}").as_bytes());
        } else {
            out.push(c);
        }
    }
    out.push(b'"');
}

fn dump_sections(l: &Ltx, out: &mut Vec<u8>) {
    for s in &l.sections {
        out.push(b'[');
        esc(out, l.str(s.name));
        out.extend_from_slice(b"]\n");
        for i in &s.items {
            out.extend_from_slice(b"  ");
            esc(out, l.str(i.first));
            out.extend_from_slice(b" = ");
            esc(out, l.str(i.second));
            out.extend_from_slice(b" file ");
            esc(out, l.str(i.filename));
            out.extend_from_slice(format!(" depth {} index {}\n", i.depth, i.insertion_index).as_bytes());
        }
    }
}

fn dump_messages(messages: &[Vec<u8>], out: &mut Vec<u8>) {
    let mut sorted: Vec<&Vec<u8>> = messages.iter().collect();
    sorted.sort();
    for m in sorted {
        out.extend_from_slice(b"LOG ");
        // the C++ rig prints its log through a C string, which ends at a NUL
        let end = m.iter().position(|&c| c == 0).unwrap_or(m.len());
        esc(out, Some(&m[..end]));
        out.push(b'\n');
    }
}

fn dump(result: &Result<Ltx, ltx::Error>) -> Vec<u8> {
    let mut out = Vec::new();
    match result {
        Ok(l) => {
            dump_sections(l, &mut out);
            out.extend_from_slice(b"----\n");
            dump_messages(&l.messages, &mut out);
        }
        Err(_) => out.extend_from_slice(b"FATAL\n----\n"),
    }
    out
}

/// Opens a config by file name, as `CInifile(file name)` does.
fn load_by_name(fs: &mut DirFs, file_name: &[u8], print_warnings: bool) -> Option<Result<Ltx, ltx::Error>> {
    let data = fs.open(file_name)?;
    let folder = ltx::folder_of(file_name, None);
    Some(ltx::load(fs, &data, &Options { file_name, path: Some(&folder), print_warnings, lead_bytes: None }))
}

/// One test case: a folder with the files of a pretend game folder plus a file called ROOT
/// with four lines: "file" or "reader", the config to open, the include folder for "reader"
/// (or `<null>`), and "warn" to switch the DLTX warnings on.
fn run_case(dir: &Path, prefix: &[u8]) -> std::io::Result<(Vec<u8>, Option<ltx::Error>)> {
    let root_text = std::fs::read(dir.join("ROOT"))?;
    let mut lines = root_text.split(|&c| c == b'\n');
    let mut next = || lines.next().unwrap_or(b"").to_vec();
    let (mode, root, inc_path, warn) = (next(), next(), next(), next());
    let print_warnings = warn == b"warn";

    let mut fs = DirFs::new(dir, prefix)?;
    fs.remove(&[prefix, b"ROOT"].concat());

    if mode == b"reader" {
        // `CInifile(IReader*, path)`: no file name, so no mod files
        let Some(data) = fs.open(&root) else {
            return Ok((b"NOFILE\n".to_vec(), None));
        };
        let path = if inc_path == b"<null>" { None } else { Some(&inc_path[..]) };
        let result = ltx::load(&mut fs, &data, &Options { file_name: b"", path, print_warnings, lead_bytes: None });
        return Ok((dump(&result), result.err()));
    }
    match load_by_name(&mut fs, &root, print_warnings) {
        Some(result) => Ok((dump(&result), result.err())),
        // a missing file leaves the config empty
        None => Ok((b"----\n".to_vec(), None)),
    }
}

fn lossy(b: Option<&[u8]>) -> String {
    String::from_utf8_lossy(b.unwrap_or(b"")).into_owned()
}

fn run(args: &[String]) -> Result<ExitCode, Box<dyn std::error::Error>> {
    match args {
        [cmd, cases, outdir, prefix] if cmd == "cases" => {
            let mut names: Vec<_> = std::fs::read_dir(cases)?.collect::<Result<Vec<_>, _>>()?;
            names.sort_by_key(|e| e.file_name());
            let reasons = std::env::var_os("XRLTX_REASONS").is_some();
            for e in names {
                let (text, error) = run_case(&e.path(), prefix.as_bytes())?;
                if let (true, Some(error)) = (reasons, error) {
                    eprintln!("{}: stops the game: {error}", e.file_name().to_string_lossy());
                }
                let mut name = e.file_name();
                name.push(".txt");
                std::fs::write(Path::new(outdir).join(name), text)?;
            }
            Ok(ExitCode::SUCCESS)
        }
        [cmd, folder, config, rest @ ..] if (cmd == "show" && rest.len() <= 2) || (cmd == "dump" && rest.is_empty()) => {
            let mut fs = DirFs::new(Path::new(folder), PREFIX)?;
            let file_name = [PREFIX, config.replace('/', "\\").as_bytes()].concat();
            let Some(result) = load_by_name(&mut fs, &file_name, cmd == "dump") else {
                eprintln!("xrltx: no file {config} in {folder}");
                return Ok(ExitCode::FAILURE);
            };
            let stdout = std::io::stdout();
            let mut out = std::io::BufWriter::new(stdout.lock());
            if cmd == "dump" {
                out.write_all(&dump(&result))?;
                out.flush()?;
                return Ok(ExitCode::SUCCESS);
            }
            let l = result?;
            let (section, key) = (rest.first(), rest.get(1));
            let mut print = || -> std::io::Result<()> {
                for m in &l.messages {
                    writeln!(out, "; {}", String::from_utf8_lossy(m))?;
                }
                for s in &l.sections {
                    if section.is_some_and(|want| want.to_ascii_lowercase().as_bytes() != l.str(s.name).unwrap_or(b"")) {
                        continue;
                    }
                    writeln!(out, "[{}]", lossy(l.str(s.name)))?;
                    for i in &s.items {
                        if key.is_some_and(|want| want.as_bytes() != l.str(i.first).unwrap_or(b"")) {
                            continue;
                        }
                        let from = lossy(l.str(i.filename));
                        match l.str(i.second) {
                            Some(v) => writeln!(out, "    {:<32} = {:<32} ; {from}", lossy(l.str(i.first)), lossy(Some(v)))?,
                            None => writeln!(out, "    {:<67} ; {from}", lossy(l.str(i.first)))?,
                        }
                    }
                }
                out.flush()
            };
            match print() {
                Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {}
                other => other?,
            }
            Ok(ExitCode::SUCCESS)
        }
        _ => Ok(usage()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("xrltx: {e}");
            ExitCode::FAILURE
        }
    }
}
