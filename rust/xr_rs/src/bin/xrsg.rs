//! Test-rig tool for saved games (`xr_rs::save_game`).
//!
//!     xrsg <script> <output>
//!
//! Runs a script, one self-contained call per line, and prints the result of each call in
//! the same text form as the C++ driver in `rust/xr_rs/oracle/save_game`, which runs the
//! engine's own code on the same script.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::process::ExitCode;
use std::rc::Rc;

use xr_rs::core_code::stream::{Reader, Writer};
use xr_rs::net_packet::NetPacket;
use xr_rs::save_game::{self as sg, GameTime, ListedObject, Registries, Result, SaveError, SavedObject, SpawnFile, SpawnInfo};
use xr_rs::server_entity as se;

/// An object that carries the packets the script gives it.
#[derive(Clone, Default)]
struct Carrier {
    spawn: Vec<u8>,
    update: Vec<u8>,
    seen: Rc<RefCell<String>>,
}

impl Carrier {
    fn look(&mut self, p: &NetPacket) -> Vec<u8> {
        let hash = p.data.iter().fold(2166136261u32, |h, b| (h ^ u32::from(*b)).wrapping_mul(16777619));
        write!(self.seen.borrow_mut(), " {:x}.{:x}.{:x}", { p.count }, { p.r_pos }, hash).unwrap();
        p.data[..p.count.min(8000) as usize].to_vec()
    }
}

impl SavedObject for Carrier {
    fn spawn_write(&mut self, p: &mut NetPacket) -> se::Result<()> {
        p.w_begin(se::M_SPAWN)?;
        p.w_u8(1)?;
        Ok(p.w(&self.spawn)?)
    }
    fn update_write(&mut self, p: &mut NetPacket) -> se::Result<()> {
        Ok(p.w(&self.update)?)
    }
    fn spawn_read(&mut self, p: &mut NetPacket) -> se::Result<()> {
        self.spawn = self.look(p);
        Ok(())
    }
    fn update_read(&mut self, p: &mut NetPacket) -> se::Result<()> {
        self.update = self.look(p);
        Ok(())
    }
}

/// The objects made so far, in order: section name and what each was given to read.
type Created = Rc<RefCell<Vec<(Vec<u8>, Rc<RefCell<String>>)>>>;

fn creator(created: &Created) -> impl FnMut(&[u8]) -> Option<Carrier> + '_ {
    move |section| {
        if section.first() == Some(&b'?') {
            return None; // a section the game does not know
        }
        let object = Carrier::default();
        created.borrow_mut().push((section.to_vec(), object.seen.clone()));
        Some(object)
    }
}

fn hex(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return "-".into();
    }
    bytes.iter().fold(String::new(), |mut s, b| {
        write!(s, "{b:02x}").unwrap();
        s
    })
}

struct Words<'a>(std::str::SplitAsciiWhitespace<'a>);

impl<'a> Words<'a> {
    fn word(&mut self) -> &'a str {
        self.0.next().expect("bad script")
    }
    fn num(&mut self) -> u64 {
        u64::from_str_radix(self.word(), 16).expect("bad number in the script")
    }
    fn real(&mut self) -> f32 {
        f32::from_bits(self.num() as u32)
    }
    fn bytes(&mut self) -> Vec<u8> {
        let word = self.word();
        if word == "-" {
            return Vec::new();
        }
        (0..word.len() / 2).map(|i| u8::from_str_radix(&word[2 * i..2 * i + 2], 16).expect("bad bytes in the script")).collect()
    }
    fn guid(&mut self) -> sg::Guid {
        self.bytes().try_into().expect("bad guid in the script")
    }
}

fn show_created(out: &mut String, created: &Created) {
    for (name, seen) in created.borrow().iter() {
        write!(out, " [{}{}]", hex(name), seen.borrow()).unwrap();
    }
}

fn show_registries(out: &mut String, registries: &mut Registries) -> Result<()> {
    for (of, marks) in &registries.map_locations {
        for m in marks {
            write!(out, " mark {of:x} {:x} {} {} {:x} {}", m.object_id, hex(m.spot_type), hex(m.hint), m.flags, hex(m.owner_task_id)).unwrap();
        }
    }
    // in the order the rig's stand-in for the game's text class gives
    registries.specific_characters.0.sort();
    let mut w = Writer::new();
    registries.save(&mut w)?;
    write!(out, " {}", hex(w.data())).unwrap();
    Ok(())
}

fn call(s: &mut Words, created: &Created) -> Result<String> {
    let mut out = String::new();
    match s.word() {
        "valid" => out = u8::from(sg::valid_saved_game(&s.bytes())).to_string(),
        "valid_header" => out = u8::from(sg::valid_header(&mut Reader::new(&s.bytes())?)?).to_string(),
        "container" => out = hex(&sg::write_container(s.num() as u32)),
        "load" => {
            let data = s.bytes();
            let mut save = sg::read_save(&data, creator(created))?;
            let t = save.time;
            write!(out, "{:x} {:x} {:x} {:x}", save.version, t.game_time, t.time_factor.to_bits(), t.normal_time_factor.to_bits()).unwrap();
            write!(out, " {} {}", hex(&save.spawn.spawn_name), hex(&save.spawn.guid)).unwrap();
            show_created(&mut out, created);
            show_registries(&mut out, &mut save.registries)?;
        }
        "registry" => {
            let version = s.num() as u32;
            let data = s.bytes();
            show_registries(&mut out, &mut Registries::load(&mut Reader::new(&data)?, version)?)?;
        }
        "save" => {
            let started = s.num() as u32;
            let elapsed = (s.num() as u32).wrapping_sub(started);
            let mut time = GameTime { game_time: s.num(), time_factor: s.real(), normal_time_factor: s.real() };
            let (spawn_name, guid) = (s.bytes(), s.guid());
            let known = s.num() != 0;
            let level = (s.num() as u8, s.bytes());
            let spawn = SpawnInfo { spawn_name, guid, level: known.then_some(level) };
            let vertices: std::collections::BTreeSet<u16> = (0..s.num()).map(|_| s.num() as u16).collect();
            let mut objects = BTreeMap::new();
            for _ in 0..s.num() {
                let id = s.num() as u16;
                let parent = s.num() as u16;
                let (can_save, redundant) = (s.num() != 0, s.num() != 0);
                let children = (0..s.num()).map(|_| s.num() as u16).collect();
                let object = Carrier { spawn: s.bytes(), update: s.bytes(), ..Carrier::default() };
                objects.entry(id).or_insert(ListedObject { object, parent, children, can_save, redundant });
            }
            let data = sg::write_save(&mut time, elapsed, &spawn, vertices, &mut objects, &Registries::default())?;
            // the C++ driver writes everything but the registries; empty, those are 8 + 7 * 4 + 1 bytes
            write!(out, "{:x} {}", time.game_time, hex(&data[..data.len() - 37])).unwrap();
        }
        "menu" => {
            let file = s.bytes();
            if !sg::valid_saved_game(&file) {
                return Ok("4d 0 ff - 3f ?".into());
            }
            let (size, packed) = sg::read_container(&file)?;
            // the rig's stand-in for unpacking
            let mut data = vec![0; size as usize];
            let n = packed.len().min(data.len());
            data[..n].copy_from_slice(&packed[..n]);
            let summary = sg::read_summary(&data, creator(created))?;
            write!(out, "{:x} 1", summary.game_time).unwrap();
            match summary.spawn {
                None => out += " ff - 3f ?",
                Some(SpawnInfo { level: Some((id, name)), .. }) => write!(out, " {id:x} {} 3f ?", hex(&name)).unwrap(),
                Some(spawn) => write!(out, " ff - {} {}", hex(&spawn.spawn_name), hex(&spawn.guid)).unwrap(),
            }
            show_created(&mut out, created);
        }
        "spawn_file" => {
            let data = s.bytes();
            let mut file = SpawnFile::load(&mut Reader::new(&data)?, creator(created))?;
            let h = file.header;
            write!(out, "{:x} {} {} {:x} {:x}", h.version, hex(&h.guid), hex(&h.graph_guid), h.count, h.level_count).unwrap();
            show_created(&mut out, created);
            let mut w = Writer::new();
            file.save(&mut w, &s.bytes(), &s.bytes())?;
            write!(out, " {}", hex(w.data())).unwrap();
        }
        op => panic!("bad script: {op}"),
    }
    Ok(out)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let [_, script, output] = &args[..] else {
        eprintln!("usage: xrsg <script> <output>");
        return ExitCode::from(2);
    };
    let script = std::fs::read_to_string(script).expect("cannot read the script");
    let why = std::env::var_os("WHY").is_some();
    let mut text = String::new();
    // Only the lists as the game keeps them, for `known.sh`
    #[cfg(not(windows))]
    let is_known = std::env::var_os("KNOWN").is_some();
    #[cfg(not(windows))]
    if is_known {
        xr_rs::interface::map_marks::WITHOUT_LOOKS.store(true, std::sync::atomic::Ordering::Relaxed);
        unsafe { xr_rs::interface::map_marks::xr_rs_map_marks_start() };
    }
    for line in script.lines() {
        #[cfg(not(windows))]
        if is_known {
            let mut words = Words(line.split_ascii_whitespace());
            let result = match words.word() {
                "registry" => {
                    let version = words.num() as u32;
                    xr_rs::alife::known::read_and_write(&words.bytes(), version)
                }
                "load" => {
                    let data = words.bytes();
                    sg::read_save(&data, creator(&Created::default())).and_then(|save| xr_rs::alife::known::read_and_write(&data, save.version))
                }
                _ => Ok(Vec::new()),
            };
            text += &result.map_or_else(|why| format!("error {why:?}"), |data| hex(&data));
            text.push('\n');
            continue;
        }
        let created = Created::default();
        text += &match call(&mut Words(line.split_ascii_whitespace()), &created) {
            Ok(result) => result,
            Err(e @ SaveError::Object(se::SpawnError::Packet(_))) if why => format!("error: packet {e}"),
            Err(e) if why => format!("error: {e:?}"),
            Err(_) => "error".into(),
        };
        text.push('\n');
    }
    std::fs::write(output, text).expect("cannot write the output");
    ExitCode::SUCCESS
}
