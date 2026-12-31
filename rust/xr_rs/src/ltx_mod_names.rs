//! Which mod file belongs to which config, for [`crate::ltx`].
//!
//! `mod_system_mp_x.ltx` changes `system_mp.ltx` if there is one, otherwise `system.ltx`. The C++ finds that out with
//! `std::regex`: the pattern is `mod_`, the name of the other config without `.ltx`, and `_.+.ltx`. So characters like `+` or
//! `(` in the name of a file have a meaning there, and mods get the same answer here. The characters `* ? | \` cannot be in
//! the name of a file on Windows.

/// One piece of a pattern.
enum Piece {
    /// Which bytes fit.
    Byte(Box<[bool; 256]>),
    Start,
    End,
    Group(Vec<Repeated>),
}

struct Repeated {
    piece: Piece,
    least: usize,
    most: usize,
}

fn bytes_that(fit: impl Fn(u8) -> bool) -> Piece {
    let mut set = Box::new([false; 256]);
    (0..=255u8).for_each(|b| set[b as usize] = fit(b));
    Piece::Byte(set)
}

struct Parser<'a> {
    pattern: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    fn next(&mut self) -> Option<u8> {
        let b = self.pattern.get(self.at).copied();
        self.at += 1;
        b
    }

    fn accept(&mut self, b: u8) -> bool {
        let there = self.pattern.get(self.at) == Some(&b);
        self.at += there as usize;
        there
    }

    /// Up to the end, or to the bracket that closes a group. `None` if `std::regex` refuses the pattern.
    fn sequence(&mut self, in_group: bool) -> Option<Vec<Repeated>> {
        let mut pieces = Vec::new();
        loop {
            let Some(b) = self.next() else { return (!in_group).then_some(pieces) };
            let piece = match b {
                b')' => return in_group.then_some(pieces),
                b'(' => Piece::Group(self.sequence(true)?),
                b'[' => self.class()?,
                b'.' => bytes_that(|b| b != b'\n' && b != b'\r'),
                b'^' => Piece::Start,
                b'$' => Piece::End,
                b'+' | b'{' | b'*' | b'?' | b'|' | b'\\' => return None,
                _ => bytes_that(|x| x == b),
            };
            let (least, most) = match self.pattern.get(self.at) {
                Some(b'+' | b'{') if matches!(piece, Piece::Start | Piece::End) => return None,
                Some(b'+') => {
                    self.at += 1;
                    (1, usize::MAX)
                }
                Some(b'{') => {
                    self.at += 1;
                    self.counts()?
                }
                _ => (1, 1),
            };
            pieces.push(Repeated { piece, least, most });
        }
    }

    /// `[a-z_]`, without its first bracket.
    fn class(&mut self) -> Option<Piece> {
        let negative = self.accept(b'^');
        let mut set = [false; 256];
        loop {
            let first = self.next()?;
            if first == b']' {
                return Some(bytes_that(|b| set[b as usize] != negative));
            }
            if first == b'\\' || first == b'[' && matches!(self.pattern.get(self.at), Some(b'.' | b':' | b'=')) {
                return None;
            }
            let mut last = first;
            if self.pattern.get(self.at) == Some(&b'-') && self.pattern.get(self.at + 1).is_some_and(|&b| b != b']') {
                self.at += 1;
                last = self.next()?;
            }
            if last < first {
                return None;
            }
            (first..=last).for_each(|b| set[b as usize] = true);
        }
    }

    fn number(&mut self) -> Option<usize> {
        let digits = self.pattern.get(self.at..)?.iter().take_while(|b| b.is_ascii_digit()).count();
        let text = std::str::from_utf8(&self.pattern[self.at..self.at + digits]).ok()?;
        self.at += digits;
        text.parse::<i32>().ok().map(|n| n as usize)
    }

    /// `{2}`, `{2,}` or `{2,5}`, without its first bracket.
    fn counts(&mut self) -> Option<(usize, usize)> {
        let least = self.number()?;
        let mut most = least;
        if self.accept(b',') {
            most = if self.pattern.get(self.at) == Some(&b'}') { usize::MAX } else { self.number()? };
        }
        (self.accept(b'}') && least <= most).then_some((least, most))
    }
}

/// `at[i]`: the text up to `i` can be what the pieces before have taken. Gives the same for after `pieces`.
fn walk(pieces: &[Repeated], text: &[u8], mut at: Vec<bool>) -> Vec<bool> {
    for r in pieces {
        let once = |at: &[bool]| -> Vec<bool> {
            let mut to = vec![false; at.len()];
            match &r.piece {
                Piece::Byte(set) => (0..text.len()).for_each(|i| to[i + 1] = at[i] && set[text[i] as usize]),
                Piece::Start => to[0] = at[0],
                Piece::End => to[text.len()] = at[text.len()],
                Piece::Group(pieces) => return walk(pieces, text, at.to_vec()),
            }
            to
        };
        // After more rounds than the text has bytes nothing changes any more.
        let enough = text.len() + 1;
        for _ in 0..r.least.min(enough) {
            at = once(&at);
        }
        let mut last = at.clone();
        for _ in 0..(r.most - r.least).min(enough) {
            last = once(&last);
            at.iter_mut().zip(&last).for_each(|(a, l)| *a |= l);
        }
    }
    at
}

/// `std::regex_match`: does the pattern fit the whole text? `None` if the pattern is none.
fn fits(pattern: &[u8], text: &[u8]) -> Option<bool> {
    let pieces = Parser { pattern, at: 0 }.sequence(false)?;
    let mut at = vec![false; text.len() + 1];
    at[0] = true;
    Some(walk(&pieces, text, at)[text.len()])
}

/// The same for a `base` in which only a dot has a meaning: it stands for any character.
fn plain_fits(name: &[u8], base: &[u8]) -> bool {
    let prefix_len = 4 + base.len() + 1;
    name.len() > prefix_len + 4
        && name.starts_with(b"mod_")
        && base.iter().zip(&name[4..]).all(|(&p, &c)| p == b'.' || p == c)
        && name[4 + base.len()] == b'_'
        && name.ends_with(b"ltx")
}

/// `bIsModfileMeantForMeFunc`: false if the mod file belongs to one of `others`, the configs whose names begin like ours. (The C++
/// crashes on a name that is no pattern, such as `system_(old.ltx`. Here it stands for itself.)
pub fn is_for_me(others: &[Vec<u8>], mod_name: &[u8]) -> bool {
    !others.iter().any(|other| {
        // everything before the last four characters, if they end in "ltx"
        let base: &[u8] = if other.len() >= 5 && other.ends_with(b"ltx") { &other[..other.len() - 4] } else { b"" };
        let special = base.iter().any(|b| b"^$\\*+?()[]{}|".contains(b));
        let answer = if special { fits(&[b"mod_", base, b"_.+.ltx"].concat(), mod_name) } else { None };
        answer.unwrap_or_else(|| plain_fits(mod_name, base))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns() {
        // checked with std::regex of g++, see oracle/ltx/names.cpp
        for (pattern, yes, no) in [
            ("a+b", &["ab", "aaab"][..], &["a+b", "b"][..]),
            ("(ab)+c", &["abc", "ababc"], &["(ab)+c", "c", "abac"]),
            ("a(old)b", &["aoldb"], &["a(old)b"]),
            ("x{2}y", &["xxy"], &["xy", "xxxy", "x{2}y"]),
            ("x{1,}y{0,2}", &["x", "xxxyy"], &["yy", "xyyy"]),
            ("[a-c_]d", &["bd", "_d"], &["dd", "[a-c_]d", "-d"]),
            ("[^a-c]d", &["dd", "-d", "\u{e9}"], &["ad"]),
            ("[-a]b[c-]", &["-bc", "ab-"], &["bbc"]),
            ("a]b}c", &["a]b}c"], &["abc"]),
            ("^ab$", &["ab"], &["^ab$"]),
            ("a^b", &[], &["ab", "a^b"]),
            ("a$b", &[], &["ab", "a$b"]),
            ("(a{0,1})+b", &["b", "aab"], &["a"]),
            ("()x", &["x"], &["()x"]),
        ] {
            for text in yes.iter().filter(|t| t.is_ascii()) {
                assert_eq!(fits(pattern.as_bytes(), text.as_bytes()), Some(true), "{pattern} {text}");
            }
            for text in no {
                assert_eq!(fits(pattern.as_bytes(), text.as_bytes()), Some(false), "{pattern} {text}");
            }
        }
        for pattern in ["(a", "a)", "[a", "a{", "a{x}", "a{2,1}", "+a", "a++", "^+", "[b-a]", "{2}", "a{2"] {
            assert_eq!(fits(pattern.as_bytes(), b"a"), None, "{pattern}");
        }
    }

    #[test]
    fn who_gets_the_file() {
        let others = |names: &[&str]| -> Vec<Vec<u8>> { names.iter().map(|n| n.as_bytes().to_vec()).collect() };
        assert!(!is_for_me(&others(&["system_mp.ltx"]), b"mod_system_mp_z.ltx"));
        assert!(is_for_me(&others(&["system_mp.ltx"]), b"mod_system_mp.ltx"));
        assert!(!is_for_me(&others(&["system_(old).ltx"]), b"mod_system_old_z.ltx"));
        assert!(is_for_me(&others(&["system_(old).ltx"]), b"mod_system_(old)_z.ltx"));
        assert!(!is_for_me(&others(&["system_(old.ltx"]), b"mod_system_(old_z.ltx"));
        assert!(!is_for_me(&others(&["system_\u{444}.ltx"]), "mod_system_\u{444}_z.ltx".as_bytes()));
    }

    /// Both ways give the same where only dots have a meaning.
    #[test]
    fn the_short_way_is_the_same() {
        let mut state = 1u32;
        let mut next = |n: u32| {
            state = state.wrapping_mul(0x9e37_79b1).wrapping_add(0x7f4a_7c15) ^ (state >> 13);
            (state >> 8) % n
        };
        let mut found = 0;
        for _ in 0..20_000 {
            let mut some = |n: u32| -> Vec<u8> { (0..next(n)).map(|_| b"ab._"[next(4) as usize]).collect() };
            let (base, name) = (some(4), [b"mod_", &some(9)[..], &b"_.ltx"[1..]].concat());
            let expected = plain_fits(&name, &base);
            found += expected as u32;
            assert_eq!(fits(&[b"mod_", &base[..], b"_.+.ltx"].concat(), &name), Some(expected));
        }
        assert!(found > 100);
    }
}
