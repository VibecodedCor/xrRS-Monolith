//! Makes the code of a vertex shader fit the pixel shader behind it. Direct3D 11 hands values from one to the other by their register and
//! takes no notice of their names. Direct3D 12 refuses the pair if the names, registers or kinds differ or a value is missing, and some
//! shaders of the game are like that. So the vertex shader (or what else comes before the pixel shader) is given the names that the pixel
//! shader wants for the same registers, and zeros for what it does not put out. What is calculated stays as it is.

/// A value that goes from one shader to the next
#[derive(Clone, PartialEq, Debug)]
struct Value {
    name: Vec<u8>,
    number: u32,
    /// `D3D_NAME`: 0 is a value of the shaders' own
    system: u32,
    kind: u32,
    register: u32,
    mask: u8,
}
const POSITION: u32 = 1;

fn word(of: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(of.get(at..at + 4)?.try_into().unwrap()))
}
/// The parts of the code: name and contents
fn parts(code: &[u8]) -> Option<Vec<([u8; 4], &[u8])>> {
    if !code.starts_with(b"DXBC") {
        return None;
    }
    let part = |i: usize| {
        let at = word(code, 32 + i * 4)? as usize;
        let size = word(code, at + 4)? as usize;
        Some((code[at..at + 4].try_into().unwrap(), code.get(at + 8..at + 8 + size)?))
    };
    (0..word(code, 28)? as usize).map(part).collect()
}
fn values(part: &[u8]) -> Option<Vec<Value>> {
    let first = word(part, 4)? as usize;
    let value = |i: usize| {
        let at = |field: usize| word(part, first + i * 24 + field * 4);
        let name = part.get(at(0)? as usize..)?;
        let name = name[..name.iter().position(|&c| c == 0)?].to_vec();
        Some(Value { name, number: at(1)?, system: at(2)?, kind: at(3)?, register: at(4)?, mask: at(5)? as u8 })
    };
    (0..word(part, 0)? as usize).map(value).collect()
}
/// The part of the code with what it puts out
fn written(values: &[Value]) -> Vec<u8> {
    let mut to = Vec::new();
    let mut put = |word: u32| to.extend(word.to_le_bytes());
    put(values.len() as u32);
    put(8);
    let mut name_at = 8 + values.len() * 24;
    for v in values {
        // After the mask comes what is never written of it.
        [name_at as u32, v.number, v.system, v.kind, v.register, v.mask as u32 | ((!v.mask & 15) as u32) << 8].into_iter().for_each(&mut put);
        name_at += v.name.len() + 1;
    }
    for v in values {
        to.extend(&v.name);
        to.push(0);
    }
    to.resize(to.len().next_multiple_of(4), 0xAB);
    to
}

fn is_there(from: &[Value], wanted: &Value) -> bool {
    match wanted.system {
        0 => from.iter().any(|v| {
            v.name.eq_ignore_ascii_case(&wanted.name) && (v.number, v.system, v.kind, v.register) == (wanted.number, 0, wanted.kind, wanted.register) && v.mask & wanted.mask == wanted.mask
        }),
        POSITION => from.iter().any(|v| (v.system, v.register) == (POSITION, wanted.register)),
        // The graphics card makes the others.
        _ => true,
    }
}

// ---- instructions ----

const OUTPUT: u32 = 2;
const DECLARE_OUTPUT: u32 = 101;
/// Those of the system: a vertex number and such, and position
const DECLARE_SYSTEM: [u32; 2] = [102, 103];
const DECLARE_RANGE: u32 = 91;
const TABLE: u32 = 53;
const fn is_declaration(code: u32) -> bool {
    matches!(code, 88..=106 | 143..=162)
}
/// Goes past the operand at the front, gives each register for output that it names to `see`, and returns how many words it had.
/// None where a register is not named by a plain number, or for doubles.
fn operand(words: &mut [u32], see: &mut impl FnMut(&mut u32)) -> Option<usize> {
    let token = *words.first()?;
    let mut at = 1;
    let mut is_more = token >> 31 != 0;
    while is_more {
        is_more = words.get(at)? >> 31 != 0;
        at += 1;
    }
    let kind = token >> 12 & 0xFF;
    match kind {
        4 => return Some(at + if token & 3 == 2 { 4 } else { 1 }),
        5 => return None,
        _ => (),
    }
    for index in 0..token >> 20 & 3 {
        let form = token >> (22 + index * 3) & 7;
        match form {
            0 => {
                let number = words.get_mut(at)?;
                if kind == OUTPUT && index == 0 {
                    see(number);
                }
                at += 1;
            }
            2 | 3 if kind != OUTPUT => {
                at += (form == 3) as usize;
                at += operand(words.get_mut(at..)?, see)?;
            }
            _ => return None,
        }
    }
    Some(at)
}
/// Where each instruction begins, what it is, and its length
fn instructions(words: &[u32]) -> Option<Vec<(usize, u32, usize)>> {
    let (mut to, mut at) = (Vec::new(), 2);
    while at < words.len() {
        let code = words[at] & 0x7FF;
        let length = if code == TABLE { *words.get(at + 1)? } else { words[at] >> 24 & 0x7F } as usize;
        if length == 0 || at + length > words.len() {
            return None;
        }
        to.push((at, code, length));
        at += length;
    }
    Some(to)
}
/// Exchanges two registers for output
fn exchange(words: &mut [u32], a: u32, b: u32) -> Option<()> {
    let mut see = |register: &mut u32| {
        if *register == a {
            *register = b;
        } else if *register == b {
            *register = a;
        }
    };
    for (at, code, length) in instructions(words)? {
        let here = &mut words[at..at + length];
        let mut from = 1;
        if code == DECLARE_OUTPUT || DECLARE_SYSTEM.contains(&code) {
            operand(&mut here[1..], &mut see)?;
        } else if code == DECLARE_RANGE && here[1] >> 12 & 0xFF == OUTPUT {
            return None;
        } else if code != TABLE && !is_declaration(code) {
            let mut is_more = here[0] >> 31 != 0;
            while is_more {
                is_more = here.get(from)? >> 31 != 0;
                from += 1;
            }
            while from < length {
                from += operand(&mut here[from..], &mut see)?;
            }
        }
    }
    Some(())
}
/// An operand that names parts of a register for output
fn output(mask: u8) -> u32 {
    0x0010_2002 | (mask as u32) << 4
}
/// Declares these instead of what was declared for their registers, and puts zeros into what is named so
fn declare(words: &[u32], values: &[Value], zeros: &[(u32, u8)]) -> Option<Vec<u32>> {
    let all = instructions(words)?;
    let is_old = |&(at, code, _): &(usize, u32, usize)| code == DECLARE_OUTPUT && values.iter().any(|v| v.register == words[at + 2]);
    let is_output = |code: u32| code == DECLARE_OUTPUT || DECLARE_SYSTEM.contains(&code);
    let after = all.iter().rposition(|i| is_output(i.1))?;
    let body = all.iter().rposition(|i| is_declaration(i.1))?;
    let mut to = words[..2].to_vec();
    for (i, it) in all.iter().enumerate() {
        if !is_old(it) {
            to.extend(&words[it.0..it.0 + it.2]);
        }
        if i == after {
            values.iter().for_each(|v| to.extend([3 << 24 | DECLARE_OUTPUT, output(v.mask), v.register]));
        }
        if i == body {
            // mov o#, l(0, 0, 0, 0)
            zeros.iter().for_each(|&(register, mask)| to.extend([8 << 24 | 54, output(mask), register, 0x4002, 0, 0, 0, 0]));
        }
    }
    to[1] = to.len() as u32;
    Some(to)
}

/// The code of the shader before the pixel shader, made to fit. None if it fits already, or can't be made to.
pub fn fit(before: &[u8], pixel: &[u8]) -> Option<Vec<u8>> {
    let parts_before = parts(before)?;
    let wanted = values(parts(pixel)?.iter().find(|p| &p.0 == b"ISGN")?.1)?;
    let mut puts = values(parts_before.iter().find(|p| &p.0 == b"OSGN")?.1)?;
    if wanted.iter().all(|w| is_there(&puts, w)) {
        return None;
    }
    let is_code = |name: &[u8; 4]| name == b"SHEX" || name == b"SHDR";
    let mut words: Vec<u32> = parts_before.iter().find(|p| is_code(&p.0))?.1.chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect();

    // Position goes where the pixel shader has it, or out of the way of something else that it has there.
    if let Some(now) = puts.iter().find(|v| v.system == POSITION).map(|v| v.register) {
        let to = wanted.iter().find(|w| w.system == POSITION).map(|w| w.register);
        let is_in_the_way = to.is_none() && wanted.iter().any(|w| w.system == 0 && w.register == now);
        let free = || (0..32).find(|r| puts.iter().chain(&wanted).all(|v| v.register != *r));
        if let Some(to) = to.or(if is_in_the_way { free() } else { None }).filter(|to| *to != now) {
            exchange(&mut words, now, to)?;
            for v in &mut puts {
                v.register = if v.register == now { to } else if v.register == to { now } else { v.register };
            }
        }
    }

    let mut new: Vec<Value> = wanted.iter().filter(|w| w.system == 0).cloned().collect();
    new.sort_by_key(|v| (v.register, v.mask));
    let mut zeros = Vec::new();
    for i in 0..new.len() {
        let register = new[i].register;
        if new.get(i + 1).is_some_and(|next| next.register == register) {
            continue;
        }
        if puts.iter().any(|v| v.register == register && v.system != 0) {
            return None;
        }
        // The last one of its register: whatever more is put out there goes with it.
        let has = puts.iter().filter(|v| v.register == register).fold(0, |all, v| all | v.mask);
        let wants = new.iter().filter(|v| v.register == register).fold(0, |all, v| all | v.mask);
        new[i].mask |= has & !wants;
        if wants & !has != 0 {
            zeros.push((register, wants & !has));
        }
    }
    words = declare(&words, &new, &zeros)?;

    // What the pixel shader doesn't read stays, under a name that nobody else has.
    puts.retain(|v| new.iter().all(|n| n.register != v.register));
    for (i, v) in puts.iter_mut().enumerate() {
        if v.system == 0 && new.iter().any(|n| n.number == v.number && n.name.eq_ignore_ascii_case(&v.name)) {
            (v.name, v.number) = (b"UNREAD".to_vec(), i as u32);
        }
    }
    puts.extend(new);
    puts.sort_by_key(|v| (v.register, v.mask));

    let (values, words) = (written(&puts), words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>());
    let parts: Vec<_> = (parts_before.iter()).map(|(name, old)| (*name, if name == b"OSGN" { &values[..] } else if is_code(name) { &words[..] } else { old })).collect();
    Some(container(&parts))
}

// ---- the container ----

fn container(parts: &[([u8; 4], &[u8])]) -> Vec<u8> {
    let heads = 32 + parts.len() * 4;
    let size = heads + parts.iter().map(|p| 8 + p.1.len()).sum::<usize>();
    let mut to = b"DXBC".to_vec();
    to.extend([0; 16]);
    [1, size as u32, parts.len() as u32].iter().for_each(|w| to.extend(w.to_le_bytes()));
    let mut at = heads;
    for part in parts {
        to.extend((at as u32).to_le_bytes());
        at += 8 + part.1.len();
    }
    for (name, contents) in parts {
        to.extend(name);
        to.extend((contents.len() as u32).to_le_bytes());
        to.extend(*contents);
    }
    let sum = checksum(&to[20..]);
    to[4..20].copy_from_slice(&sum);
    to
}
/// As Microsoft's compiler makes it: MD5 with an end of its own. Direct3D refuses code without it.
fn checksum(of: &[u8]) -> [u8; 16] {
    let (bits, last) = ((of.len() as u32).wrapping_mul(8), (of.len() as u32).wrapping_mul(2) | 1);
    let (whole, rest) = of.split_at(of.len() / 64 * 64);
    let mut end = Vec::with_capacity(128);
    if rest.len() < 56 {
        end.extend(bits.to_le_bytes());
        end.extend(rest);
        end.push(0x80);
        end.resize(60, 0);
    } else {
        end.extend(rest);
        end.push(0x80);
        end.resize(64, 0);
        end.extend(bits.to_le_bytes());
        end.resize(124, 0);
    }
    end.extend(last.to_le_bytes());

    const TURNS: [[u32; 4]; 4] = [[7, 12, 17, 22], [5, 9, 14, 20], [4, 11, 16, 23], [6, 10, 15, 21]];
    let adds: [u32; 64] = core::array::from_fn(|i| (((i + 1) as f64).sin().abs() * 4294967296.0) as u32);
    let mut sum = [0x6745_2301u32, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476];
    for block in whole.chunks_exact(64).chain(end.chunks_exact(64)) {
        let [mut a, mut b, mut c, mut d] = sum;
        for i in 0..64 {
            let (mixed, which) = match i / 16 {
                0 => (b & c | !b & d, i),
                1 => (d & b | !d & c, (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), 7 * i % 16),
            };
            let word = u32::from_le_bytes(block[which * 4..which * 4 + 4].try_into().unwrap());
            let turned = a.wrapping_add(mixed).wrapping_add(adds[i]).wrapping_add(word).rotate_left(TURNS[i / 16][i % 4]);
            (a, d, c, b) = (d, c, b, b.wrapping_add(turned));
        }
        for (to, with) in sum.iter_mut().zip([a, b, c, d]) {
            *to = to.wrapping_add(with);
        }
    }
    let mut to = [0; 16];
    to.chunks_exact_mut(4).zip(sum).for_each(|(to, word)| to.copy_from_slice(&word.to_le_bytes()));
    to
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_of_the_checksum() {
        // A container that is taken apart and put together again has the checksum that the compiler gave it, whatever its length.
        for more in 0..20 {
            let text = format!("float4 main(float4 a : A{}) : SV_Target {{ return a * {more}; }}", "B".repeat(more));
            // SAFETY: the text and names are whole
            let code = unsafe { super::super::pipelines::compile(&text, windows::core::s!("main"), windows::core::s!("ps_5_0")) }.unwrap();
            // SAFETY: the compiler's own memory
            let code = unsafe { core::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize()) };
            assert_eq!(checksum(&code[20..]), code[4..20]);
            let again = container(&parts(code).unwrap());
            assert_eq!(again[4..20], checksum(&again[20..]));
        }
    }
}
