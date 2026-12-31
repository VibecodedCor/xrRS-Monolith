//! The rules of the console. The commands themselves are C++ objects that every library of the
//! game registers; here they are a name and a pointer that is only handed back.

use super::numbers::{fixed, scan_any_ints, scientific};
use crate::num;
use std::collections::BTreeMap;
use std::ops::Bound;

/// `EPS` of the engine: how far outside its range a single number may lie.
const EPS: f32 = 0.0000100;
/// Prefix for commands that are sent to a server.
const REMOTE: &[u8] = b"ra ";
/// How many suggestions the list holds and how many of them are in view.
pub const MAX_TIPS: usize = 220;
pub(super) const TIPS_IN_VIEW: i32 = 14;

// ---- what was typed ----

/// The line without spaces at the start and with single spaces between the words. Two or more
/// spaces at the end leave one.
pub fn clean_line(line: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(line.len());
    let mut rest = line;
    while !rest.is_empty() {
        let spaces = rest.iter().take_while(|&&c| c == b' ').count();
        rest = &rest[spaces..];
        let word = rest.iter().take_while(|&&c| c != b' ').count();
        out.extend_from_slice(&rest[..word]);
        out.push(b' ');
        rest = rest.get(word + 1..).unwrap_or(&[]);
    }
    out.pop();
    out
}

/// The command and its arguments: what is before and after the first space.
pub fn split_line(line: &[u8]) -> (&[u8], &[u8]) {
    let n = line.iter().take_while(|&&c| c != b' ').count();
    (&line[..n], line.get(n + 1..).unwrap_or(&[]))
}

/// The file that `cfg_load` means: with the ending `.ltx`, whatever ending was given.
pub fn config_name(args: &[u8]) -> Vec<u8> {
    // A dot in the name of a folder is not an end.
    let end = args.iter().rposition(|c| b".\\/".contains(c)).filter(|&at| args[at] == b'.').unwrap_or(args.len());
    [&args[..end], b".ltx"].concat()
}

/// A line of `user.ltx`.
pub fn save_line(name: &[u8], value: &[u8]) -> Vec<u8> {
    [name, b" ", value, b"\r\n"].concat()
}

// ---- values ----

/// What a switch is set to.
pub fn read_switch(args: &[u8]) -> Option<bool> {
    match args {
        b"on" | b"1" => Some(true),
        b"off" | b"0" => Some(false),
        _ => None,
    }
}

pub fn read_float(args: &[u8], min: f32, max: f32) -> Option<f32> {
    let v = num::atof(args) as f32;
    // written like this for NaN, which the game accepts
    (!(v < min - EPS || v > max + EPS)).then_some(v)
}

pub fn read_int(args: &[u8], min: i32, max: i32) -> Option<i32> {
    let v = num::atoi(args);
    (min..=max).contains(&v).then_some(v)
}

/// Several numbers with commas between them, with or without a bracket in front.
fn read_list<T: Copy + PartialOrd + Default, const N: usize>(
    args: &[u8],
    min: &[T; N],
    max: &[T; N],
    scan: fn(&[u8], &mut [T]) -> usize,
) -> Option<[T; N]> {
    let mut v = [T::default(); N];
    if scan(args, &mut v) != N && scan(args.strip_prefix(b"(")?, &mut v) != N {
        return None;
    }
    let outside = (0..N).any(|i| v[i] < min[i] || v[i] > max[i]);
    (!outside).then_some(v)
}

pub fn read_floats<const N: usize>(args: &[u8], min: &[f32; N], max: &[f32; N]) -> Option<[f32; N]> {
    read_list(args, min, max, num::scan_floats)
}

pub fn read_ints<const N: usize>(args: &[u8], min: &[i32; N], max: &[i32; N]) -> Option<[i32; N]> {
    read_list(args, min, max, scan_any_ints)
}

/// The text a command that holds a text of at most `size - 1` bytes takes over.
pub fn read_text(args: &[u8], size: usize) -> &[u8] {
    if args == b"(NULL)" { b"" } else { &args[..args.len().min(size - 1)] }
}

/// What to tell about a value.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tell {
    /// The value, as it is saved.
    Value,
    /// What may be typed.
    Range,
    /// The first suggestion.
    Tip,
}

pub fn tell_float(tell: Tell, v: f32, min: f32, max: f32) -> String {
    let range = format!("[{},{}]", fixed(min, 3), fixed(max, 3));
    match tell {
        Tell::Value => fixed(v, 5).trim_end_matches('0').into(),
        Tell::Range => format!("float value in range {range}"),
        Tell::Tip => format!("{} (current) {range}", fixed(v, 5)),
    }
}

pub fn tell_int(tell: Tell, v: i32, min: i32, max: i32) -> String {
    match tell {
        Tell::Value => v.to_string(),
        Tell::Range => format!("integer value in range [{min},{max}]"),
        Tell::Tip => format!("{v} (current) [{min},{max}]"),
    }
}

fn join<T: Copy>(v: &[T], between: &str, write: impl Fn(T) -> String) -> String {
    v.iter().map(|&x| write(x)).collect::<Vec<_>>().join(between)
}

fn tell_list<T: Copy>(tell: Tell, kind: &str, v: &[T], min: &[T], max: &[T], write: fn(T) -> String) -> String {
    match tell {
        Tell::Value => format!("({})", join(v, ", ", write)),
        Tell::Range => format!("{kind}{} in range [{}]-[{}]", min.len(), join(min, ",", write), join(max, ",", write)),
        Tell::Tip => format!("({}) (current) [({})-({})]", join(v, ", ", write), join(min, ",", write), join(max, ",", write)),
    }
}

pub fn tell_floats(tell: Tell, v: &[f32], min: &[f32], max: &[f32]) -> String {
    tell_list(tell, "vector", v, min, max, if tell == Tell::Value { |x| fixed(x, 6) } else { scientific })
}

pub fn tell_ints(tell: Tell, v: &[i32], min: &[i32], max: &[i32]) -> String {
    tell_list(tell, "ivector", v, min, max, |x| x.to_string())
}

// ---- commands and suggestions ----

/// The commands by name, in the order of the bytes.
pub struct Commands<C> {
    by_name: BTreeMap<Box<[u8]>, C>,
}

impl<C> Default for Commands<C> {
    fn default() -> Self {
        Commands { by_name: BTreeMap::new() }
    }
}

impl<C> Commands<C> {
    /// A second command of the same name takes the place of the first.
    pub fn add(&mut self, name: &[u8], command: C) {
        self.by_name.insert(name.into(), command);
    }
    pub fn remove(&mut self, name: &[u8]) {
        self.by_name.remove(name);
    }
    pub fn clear(&mut self) {
        self.by_name.clear();
    }
    pub fn find(&self, name: &[u8]) -> Option<&C> {
        self.by_name.get(name)
    }
    pub fn find_mut(&mut self, name: &[u8]) -> Option<&mut C> {
        self.by_name.get_mut(name)
    }

    /// All of them, in the order of their names
    pub fn all(&self) -> impl Iterator<Item = (&[u8], &C)> + '_ {
        self.by_name.iter().map(|(name, command)| (&name[..], command))
    }

    /// Tab: the line with the first command after the typed name.
    pub fn next(&self, typed: &[u8]) -> Option<Vec<u8>> {
        let (remote, typed) = split_remote(typed);
        let from = [typed, b" "].concat();
        let (name, _) = self.by_name.range::<[u8], _>((Bound::Included(&from[..]), Bound::Unbounded)).next()?;
        Some([remote, name].concat())
    }

    /// Shift and Tab: with the last one before it.
    pub fn previous(&self, typed: &[u8]) -> Option<Vec<u8>> {
        let (remote, typed) = split_remote(typed);
        let (name, _) = self.by_name.range::<[u8], _>((Bound::Unbounded, Bound::Excluded(typed))).next_back()?;
        Some([remote, name].concat())
    }

    /// The suggestions for a typed name: first the commands that start with it, in any case, then
    /// those that have it, in this case, somewhere else.
    pub fn suggest(&self, typed: &[u8]) -> Vec<Tip> {
        let starts = |name: &[u8]| name.get(..typed.len()).is_some_and(|n| n.eq_ignore_ascii_case(typed));
        let first = self.by_name.keys().filter(|name| starts(name)).map(|name| Tip::new(name, 0, typed.len()));
        let then = self.by_name.keys().filter(|name| !starts(name)).filter_map(|name| Some(Tip::new(name, position(name, typed)?, typed.len())));
        first.chain(then).take(MAX_TIPS).collect()
    }
}

/// The prefix of a line for a server, and the rest.
fn split_remote(typed: &[u8]) -> (&[u8], &[u8]) {
    typed.split_at(if typed.starts_with(REMOTE) { REMOTE.len() } else { 0 })
}

/// `strstr`: where the text has this part.
pub fn position(text: &[u8], part: &[u8]) -> Option<usize> {
    if part.is_empty() {
        return Some(0);
    }
    text.windows(part.len()).position(|w| w == part)
}

/// How many lines a command remembers
const LATELY: usize = 10;

/// What the player gave a command lately, the newest last
#[derive(Default)]
pub struct Lately(Vec<Box<[u8]>>);

impl Lately {
    pub fn add(&mut self, args: &[u8]) {
        if args.is_empty() || self.0.iter().any(|a| **a == *args) {
            return;
        }
        self.0.push(args.into());
        if self.0.len() > LATELY {
            self.0.remove(0);
        }
    }

    /// The newest first
    pub fn all(&self) -> impl Iterator<Item = &[u8]> + '_ {
        self.0.iter().rev().map(|a| &a[..])
    }
}

// ---- the list of suggestions ----

/// One of the list, and which part of it was typed. `text` ends with a zero byte, for C++.
#[derive(Clone, PartialEq, Debug)]
pub struct Tip {
    pub text: Vec<u8>,
    pub start: i32,
    pub end: i32,
}

impl Tip {
    fn new(text: &[u8], start: usize, len: usize) -> Self {
        Tip { text: [text, b"\0"].concat(), start: start as i32, end: (start + len) as i32 }
    }
}

/// What the player does to the mark in the list.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Move {
    Next,
    Previous,
    First,
    Last,
    PageUp,
    PageDown,
}

/// What a list of suggestions is about.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
#[repr(u32)]
pub enum About {
    #[default]
    Nothing,
    Names,
    Values,
}

/// The suggestions below the typed line.
pub struct Tips {
    pub list: Vec<Tip>,
    /// The marked one, or -1, and the first in view.
    pub marked: i32,
    pub first: i32,
    pub about: About,
    /// Esc: not shown until the line changes.
    pub hidden: bool,
    /// The command whose values are suggested, with a zero byte.
    pub command: Vec<u8>,
    typed_len: usize,
    /// Only values with this part are suggested.
    part: Vec<u8>,
}

impl Default for Tips {
    fn default() -> Self {
        Tips { list: vec![], marked: -1, first: 0, about: About::Nothing, hidden: false, command: vec![0], typed_len: 0, part: vec![] }
    }
}

impl Tips {
    pub fn unmark(&mut self) {
        (self.marked, self.first, self.hidden) = (-1, 0, false);
    }

    fn unmark_if_gone(&mut self) {
        if self.list.len() as i32 <= self.marked {
            self.unmark();
        }
    }

    pub fn marked(&self) -> Option<&Tip> {
        self.list.get(usize::try_from(self.marked).ok()?)
    }

    pub fn go(&mut self, to: Move) {
        let count = self.list.len() as i32;
        match to {
            Move::Next => self.marked += 1,
            Move::Previous => self.marked -= 1,
            Move::First => (self.marked, self.first) = (0, 0),
            Move::Last => (self.marked, self.first) = (count - 1, count - TIPS_IN_VIEW),
            Move::PageUp => self.marked -= TIPS_IN_VIEW,
            Move::PageDown => self.marked += TIPS_IN_VIEW,
        }
        // The mark stays in the list and in view.
        match to {
            Move::First => {}
            Move::Previous | Move::PageUp => {
                self.marked = self.marked.max(0);
                self.first = self.first.min(self.marked);
            }
            Move::Next | Move::Last | Move::PageDown => {
                self.marked = self.marked.min(count - 1);
                self.first = self.first.max((self.marked - TIPS_IN_VIEW + 1).max(0));
            }
        }
    }

    /// Looks at the typed line, or closes the list if there is none. If the values of a command are
    /// wanted, returns it and whether two spaces follow its name; then [`Tips::values`] has to follow.
    pub fn update<'a, C>(&mut self, typed: Option<&[u8]>, commands: &'a Commands<C>) -> Option<(&'a C, bool)> {
        self.list.clear();
        self.command = vec![0];
        let typed = typed?;
        let before = std::mem::replace(&mut self.typed_len, typed.len());
        if typed.is_empty() {
            return None;
        }
        if before != typed.len() {
            self.unmark();
        }
        let (name, args) = split_line(typed);
        if name.len() > 2 && name.len() < typed.len() {
            if self.about != About::Values {
                self.unmark();
            }
            if let Some(command) = commands.find(name) {
                let two_spaces = args.first() == Some(&b' ');
                self.part = args[two_spaces as usize..].to_vec();
                self.about = About::Values;
                self.command = [name, b"\0"].concat();
                return Some((command, two_spaces));
            }
        }
        self.list = commands.suggest(typed);
        self.about = if self.list.is_empty() { About::Nothing } else { About::Names };
        self.unmark_if_gone();
        None
    }

    /// The suggestions of the command itself.
    pub fn values<'a>(&mut self, all: impl Iterator<Item = &'a [u8]>) {
        let part = &self.part;
        self.list = all.filter_map(|text| Some(Tip::new(text, position(text, part)?, part.len()))).collect();
        if self.list.is_empty() {
            self.list.push(Tip::new(b"(empty)", 0, 0));
        }
        self.unmark_if_gone();
    }

    /// Enter: the line that a marked suggestion makes, and the mark goes. The list is shown again.
    pub fn take(&mut self) -> Option<Vec<u8>> {
        self.hidden = false;
        let text = &self.marked()?.text;
        let text = &text[..text.len() - 1];
        let line = match self.about {
            About::Names => [text, b" "].concat(),
            About::Values => [&self.command[..self.command.len() - 1], b" ", text].concat(),
            About::Nothing => return None,
        };
        self.unmark();
        Some(line)
    }
}

// ---- history ----

/// The lines typed last, newest at the end, and which of them is chosen.
pub struct History {
    lines: Vec<Vec<u8>>,
    max: usize,
    /// 0 is the newest, -1 none.
    chosen: i32,
}

impl History {
    pub fn new(max: usize) -> Self {
        History { lines: Vec::new(), max, chosen: -1 }
    }
    /// The same line twice in a row is kept once.
    pub fn add(&mut self, line: &[u8]) {
        if line.is_empty() || self.lines.last().is_some_and(|l| l == line) {
            return;
        }
        self.lines.push(line.into());
        if self.lines.len() > self.max {
            self.lines.remove(0);
        }
    }
    /// A line of the file. False when there is no room for more.
    pub fn load(&mut self, line: &[u8]) -> bool {
        self.chosen = -1;
        if !line.is_empty() {
            self.lines.push(line.into());
        }
        self.lines.len() < self.max
    }
    pub fn clear(&mut self) {
        self.lines.clear();
        self.chosen = -1;
    }
    pub fn choose_none(&mut self) {
        self.chosen = -1;
    }
    pub fn choose_newer(&mut self) {
        self.chosen = (self.chosen - 1).max(-1);
    }
    pub fn choose_older(&mut self) {
        if !self.lines.is_empty() {
            self.chosen = (self.chosen + 1).min(self.lines.len() as i32 - 1);
        }
    }
    pub fn chosen(&self) -> i32 {
        self.chosen
    }
    pub fn chosen_line(&self) -> Option<&[u8]> {
        let back = usize::try_from(self.chosen).ok()?;
        self.lines.iter().rev().nth(back).map(|l| &l[..])
    }
    pub fn lines(&self) -> &[Vec<u8>] {
        &self.lines
    }
    /// The file `console_history.txt`.
    pub fn text(&self) -> Vec<u8> {
        self.lines.iter().flat_map(|l| [&l[..], b"\r\n"]).flatten().copied().collect()
    }
}

// ---- the console ----

/// What the console knows. `C` is a command.
pub struct Console<C> {
    pub commands: Commands<C>,
    pub history: History,
    pub tips: Tips,
    /// The line that the player ran last
    last: Vec<u8>,
}

impl<C> Console<C> {
    pub fn new(history: usize) -> Self {
        Console { commands: Commands::default(), history: History::new(history), tips: Tips::default(), last: vec![] }
    }

    /// A line is run: returns it with single spaces, or nothing if it is empty. One that the player typed
    /// goes to the history. Then also whether it is another one than before.
    pub fn line(&mut self, typed: &[u8], by_player: bool) -> Option<(Vec<u8>, bool)> {
        let line = clean_line(typed);
        if line.is_empty() {
            return None;
        }
        let mut new = false;
        if by_player {
            self.history.choose_none();
            self.tips.unmark();
            new = self.last != line;
            if new {
                self.history.add(&line);
                self.last.clone_from(&line);
            }
        }
        Some((line, new))
    }

    /// The player wants an older or a newer line than the chosen one: what the edited line becomes, if it
    /// changes. After the newest one it is empty.
    pub fn choose(&mut self, older: bool) -> Option<Vec<u8>> {
        let before = self.history.chosen();
        if older {
            self.history.choose_older();
        } else {
            self.history.choose_newer();
        }
        let line = self.history.chosen_line().map(<[u8]>::to_vec);
        if line.is_some() {
            self.tips.unmark();
        }
        line.or((before != -1).then(Vec::new))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines() {
        assert_eq!(clean_line(b"  a   bc d "), b"a bc d");
        assert_eq!(clean_line(b"a  "), b"a ");
        assert_eq!(clean_line(b"   "), b"");
        assert_eq!(split_line(b"a  b"), (&b"a"[..], &b" b"[..]));
        assert_eq!(split_line(b"ab"), (&b"ab"[..], &b""[..]));
        assert_eq!(config_name(b"user.x.txt"), b"user.x.ltx");
    }

    #[test]
    fn values() {
        assert_eq!(read_float(b"1.000005", 0.0, 1.0), Some(1.000005));
        assert_eq!(read_float(b"1.1", 0.0, 1.0), None);
        assert_eq!(read_int(b"5x", 0, 5), Some(5));
        assert_eq!(read_floats(b"(1, 2,3)", &[0.0; 3], &[3.0; 3]), Some([1.0, 2.0, 3.0]));
        assert_eq!(read_floats(b" (1,2,3)", &[0.0; 3], &[3.0; 3]), None);
        assert_eq!(read_ints(b"1,2,3,4", &[0; 4], &[3; 4]), None);
        assert_eq!(tell_float(Tell::Value, 1.0, 0.0, 1.0), "1.");
        assert_eq!(tell_ints(Tell::Tip, &[1, 2], &[0, 0], &[3, 4]), "(1, 2) (current) [(0,0)-(3,4)]");
        assert_eq!(tell_floats(Tell::Range, &[], &[0.0], &[1.0]), "vector1 in range [0.000000e+00]-[1.000000e+00]");
    }

    #[test]
    fn suggestions() {
        let mut c = Commands::default();
        for (i, name) in ["g_god", "god_mode", "help", "GOD"].iter().enumerate() {
            c.add(name.as_bytes(), i);
        }
        assert_eq!(c.suggest(b"god"), [Tip::new(b"GOD", 0, 3), Tip::new(b"god_mode", 0, 3), Tip::new(b"g_god", 2, 3)]);
        assert_eq!(c.next(b"ra g_god").unwrap(), b"ra god_mode");
        assert_eq!(c.previous(b"g_god").unwrap(), b"GOD");
        assert_eq!(c.previous(b"GOD"), None);
    }

    #[test]
    fn a_command_remembers_ten() {
        let mut lately = Lately::default();
        for i in 0..12 {
            lately.add(i.to_string().as_bytes());
        }
        lately.add(b"");
        lately.add(b"5");
        let all: Vec<_> = lately.all().map(|a| String::from_utf8_lossy(a).into_owned()).collect();
        assert_eq!(all.join(" "), "11 10 9 8 7 6 5 4 3 2");
    }

    #[test]
    fn list_of_suggestions() {
        let names = ["help", "r__sun", "r__sky"];
        let mut c = Commands::default();
        (0..3).for_each(|i| c.add(names[i].as_bytes(), i));
        let mut t = Tips::default();
        assert_eq!(t.update(Some(b"r__"), &c), None);
        assert_eq!((t.list.len(), t.about), (2, About::Names));
        t.go(Move::Next);
        assert_eq!(t.take().unwrap(), b"r__sky ");
        assert_eq!(t.marked, -1);
        assert_eq!(t.update(Some(b"r__sun  o"), &c), Some((&1, true)));
        t.values([&b"on"[..], b"off", b"1"].into_iter());
        assert_eq!(t.list.len(), 2);
        t.go(Move::Last);
        assert_eq!((t.marked, t.first), (1, 0));
        assert_eq!(t.take().unwrap(), b"r__sun off");
        t.update(Some(b"help x"), &c);
        t.values([].into_iter());
        assert_eq!(t.list[0].text, b"(empty)\0");
        assert_eq!(t.update(None, &c), None);
        assert_eq!((t.list.len(), t.about), (0, About::Values));
    }

    #[test]
    fn history() {
        let mut h = History::new(2);
        for l in [&b"a"[..], b"b", b"b", b"", b"c"] {
            h.add(l);
        }
        assert_eq!(h.text(), b"b\r\nc\r\n");
        assert_eq!(h.chosen_line(), None);
        for want in [&b"c"[..], b"b", b"b"] {
            h.choose_older();
            assert_eq!(h.chosen_line(), Some(want));
        }
    }
}
