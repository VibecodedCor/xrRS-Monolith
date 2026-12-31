//! Test-rig tool for the packet reader/writer (`xr_rs::net_packet`).
//!
//!     xrpkt <script> <output>
//!
//! Runs a script of packet calls and prints what each call returned and what the packet
//! looks like afterwards, in the same text form as the C++ driver in
//! `rust/xr_rs/oracle/net_packet`, which runs the engine's own code on the same script.

use std::fmt::Write as _;
use std::process::ExitCode;

use xr_rs::net_packet::{self as np, NetPacket, PacketError, NET_PACKET_SIZE_LIMIT};

struct Args<'a> {
    tok: Vec<&'a str>,
    at: usize,
}

impl<'a> Args<'a> {
    fn next(&mut self) -> &'a str {
        let Some(t) = self.tok.get(self.at) else {
            eprintln!("script: missing argument");
            std::process::exit(2);
        };
        self.at += 1;
        t
    }
    fn peek(&self) -> &'a str {
        self.tok.get(self.at).copied().unwrap_or("")
    }
    fn num(&mut self) -> u64 {
        u64::from_str_radix(self.next(), 16).unwrap_or(0)
    }
    fn flt(&mut self) -> f32 {
        f32::from_bits(self.num() as u32)
    }
    fn vec3(&mut self) -> [f32; 3] {
        [self.flt(), self.flt(), self.flt()]
    }
    fn hex(&mut self) -> Vec<u8> {
        let s = self.next();
        if s == "-" {
            return Vec::new();
        }
        (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap_or(0)).collect()
    }
}

fn put_hex(out: &mut String, b: &[u8]) {
    if b.is_empty() {
        out.push_str(" -");
        return;
    }
    out.push(' ');
    for x in b {
        let _ = write!(out, "{x:02x}");
    }
}

fn put_f(out: &mut String, f: f32) {
    let _ = write!(out, " {:08x}", f.to_bits());
}

fn put_v(out: &mut String, v: &[f32]) {
    for &f in v {
        put_f(out, f);
    }
}

fn run_op(p: &mut NetPacket, last_position: &mut u32, op: &str, a: &mut Args, out: &mut String) -> Result<(), PacketError> {
    match op {
        "fill" => {
            let mut s = a.num().wrapping_mul(0x9E3779B97F4A7C15).wrapping_add(1);
            for b in p.data.iter_mut() {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                *b = (s >> 32) as u8;
            }
        }
        "zero" => p.data.fill(0),
        "setcount" => p.count = a.num() as u32,
        "time" => p.time_receive = a.num() as u32,
        "load" => p.construct(&a.hex())?,
        "write_start" => p.write_start(),
        "read_start" => p.read_start(),
        "r_seek" => p.r_seek(a.num() as u32),
        "r_tell" => {
            let _ = write!(out, " {:x}", p.r_tell());
        }
        "w_tell" => {
            let _ = write!(out, " {:x}", p.w_tell());
        }
        "r_eof" => {
            let _ = write!(out, " {}", p.r_eof() as u32);
        }
        "r_elapsed" => {
            let _ = write!(out, " {:x}", p.r_elapsed());
        }
        "r_advance" => p.r_advance(a.num() as u32),
        "w" => p.w(&a.hex())?,
        "w_seek" => {
            let pos = a.num() as u32;
            p.w_seek(pos, &a.hex())?
        }
        "w_begin" => p.w_begin(a.num() as u16)?,
        "w_u8" => p.w_u8(a.num() as u8)?,
        "w_s8" => p.w_s8(a.num() as i8)?,
        "w_u16" => p.w_u16(a.num() as u16)?,
        "w_s16" => p.w_s16(a.num() as i16)?,
        "w_u32" => p.w_u32(a.num() as u32)?,
        "w_s32" => p.w_s32(a.num() as i32)?,
        "w_u64" => p.w_u64(a.num())?,
        "w_s64" => p.w_s64(a.num() as i64)?,
        "w_float" => p.w_float(a.flt())?,
        "w_clientID" => p.w_client_id(a.num() as u32)?,
        "w_vec3" => p.w_vec3(a.vec3())?,
        "w_vec4" => p.w_vec4([a.flt(), a.flt(), a.flt(), a.flt()])?,
        "w_float_q16" => p.w_float_q16(a.flt(), a.flt(), a.flt())?,
        "w_float_q8" => p.w_float_q8(a.flt(), a.flt(), a.flt())?,
        "w_angle16" => p.w_angle16(a.flt())?,
        "w_angle8" => p.w_angle8(a.flt())?,
        "w_dir" => p.w_dir(a.vec3())?,
        "w_sdir" => p.w_sdir(a.vec3())?,
        "w_stringZ" => p.w_string_z(&a.hex())?,
        "w_stringZ_ss" => {
            if a.peek() == "null" {
                a.next();
                p.w_string_z(&[])?
            } else {
                p.w_string_z(&a.hex())?
            }
        }
        "w_matrix" => {
            let mut m = [[0f32; 4]; 4];
            for row in m.iter_mut() {
                for f in row.iter_mut() {
                    *f = a.flt();
                }
            }
            p.w_matrix(&m)?
        }
        "w_chunk_open8" | "w_chunk_open16" => {
            *last_position = p.w_tell();
            let _ = write!(out, " {:x}", *last_position);
            if op == "w_chunk_open16" {
                p.w_chunk_open16()?;
            } else {
                p.w_chunk_open8()?;
            }
        }
        "w_chunk_close8" | "w_chunk_close16" => {
            let pos = if a.peek() == "last" {
                a.next();
                *last_position
            } else {
                a.num() as u32
            };
            if op == "w_chunk_close16" {
                p.w_chunk_close16(pos)?
            } else {
                p.w_chunk_close8(pos)?
            }
        }
        "r" => {
            let mut b = vec![0u8; (a.num() as usize).min(NET_PACKET_SIZE_LIMIT + 1)];
            p.r(&mut b)?;
            put_hex(out, &b);
        }
        "r_begin" => {
            let (t, time) = p.r_begin();
            let _ = write!(out, " {t:x} {time:x}");
        }
        "r_u8" => {
            let _ = write!(out, " {:x}", p.r_u8()?);
        }
        "r_s8" => {
            let _ = write!(out, " {}", p.r_s8()?);
        }
        "r_u16" => {
            let _ = write!(out, " {:x}", p.r_u16()?);
        }
        "r_s16" => {
            let _ = write!(out, " {}", p.r_s16()?);
        }
        "r_u32" => {
            let _ = write!(out, " {:x}", p.r_u32()?);
        }
        "r_s32" => {
            let _ = write!(out, " {}", p.r_s32()?);
        }
        "r_u64" => {
            let _ = write!(out, " {:x}", p.r_u64()?);
        }
        "r_s64" => {
            let _ = write!(out, " {}", p.r_s64()?);
        }
        "r_float" => put_f(out, p.r_float()?),
        "r_clientID" => {
            let _ = write!(out, " {:x}", p.r_client_id()?);
        }
        "r_vec3" => put_v(out, &p.r_vec3()?),
        "r_vec4" => put_v(out, &p.r_vec4()?),
        "r_float_q16" => {
            let (mn, mx) = (a.flt(), a.flt());
            put_f(out, p.r_float_q16(mn, mx)?)
        }
        "r_float_q8" => {
            let (mn, mx) = (a.flt(), a.flt());
            put_f(out, p.r_float_q8(mn, mx)?)
        }
        "r_angle16" => put_f(out, p.r_angle16()?),
        "r_angle8" => put_f(out, p.r_angle8()?),
        "r_dir" => put_v(out, &p.r_dir()?),
        "r_sdir" => put_v(out, &p.r_sdir()?),
        "r_stringZ" | "r_stringZ_x" | "r_stringZ_ss" => put_hex(out, &p.r_string_z()?),
        "skip_stringZ" => p.skip_string_z()?,
        "r_stringZ_s" => {
            let size = a.num() as u32;
            put_hex(out, &p.r_string_z_s(size)?)
        }
        "r_matrix" => {
            for row in p.r_matrix()? {
                put_v(out, &row);
            }
        }
        "pv_compress" => {
            let _ = write!(out, " {:x}", np::pv_compress(a.vec3()));
        }
        "pv_decompress" => put_v(out, &np::pv_decompress(a.num() as u16)),
        _ => {
            eprintln!("script: unknown call {op}");
            std::process::exit(2);
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: xrpkt <script> <output>");
        return ExitCode::from(2);
    }
    let Ok(script) = std::fs::read_to_string(&args[1]) else {
        eprintln!("cannot read {}", args[1]);
        return ExitCode::from(2);
    };
    let mut out = String::with_capacity(script.len() * 2);
    let mut p = NetPacket::new();
    let mut last_position = 0u32;
    for line in script.lines() {
        let mut a = Args { tok: line.split_whitespace().collect(), at: 0 };
        if a.tok.is_empty() {
            continue;
        }
        let op = a.next();
        if op == "case" {
            let _ = writeln!(out, "case {}", a.next());
            p = NetPacket::new();
            continue;
        }
        out.push_str(op);
        match run_op(&mut p, &mut last_position, op, &mut a, &mut out) {
            Ok(()) => {}
            Err(PacketError::WriteOverflow) => out.push_str(" ERR overflow"),
            Err(PacketError::OutOfBuffer) => out.push_str(" ERR outside"),
            Err(PacketError::StringTooLong) => out.push_str(" ERR toolong"),
        }
        let mut h = 0xcbf29ce484222325u64;
        for &b in p.data.iter() {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
        let (count, r_pos) = (p.count, p.r_pos);
        let _ = writeln!(out, " | {count:x} {r_pos:x} {h:016x}");
    }
    if std::fs::write(&args[2], out).is_err() {
        eprintln!("cannot write {}", args[2]);
        return ExitCode::from(2);
    }
    ExitCode::SUCCESS
}
