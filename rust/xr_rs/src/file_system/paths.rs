//! Folder names: the lines of `fsgame.ltx`, `FS_Path`, and where an archive is mounted
//! (`CLocatorAPI::_initialize`, `LoadArchive`, `LocatorAPI_defs.cpp`).
//!
//! Kept exactly as in the C++:
//! * a path is cut at 519 bytes, the first field of a line at 15;
//! * the count of the fields after `=` stops at an empty one, so `a||b` has two;
//! * `on`, `yes`, `true` and `1` are true in lower case only;
//! * a line may name a folder of an earlier line as its root, or use the text itself;
//! * if a name comes twice, the first line stays, but the folder of the second is still scanned.

use std::collections::BTreeMap;

use super::index::{split_count, trim};
use crate::core_code::stream::Reader;

/// Longest path, `sizeof(string_path) - 1`.
pub const MAX_PATH: usize = 519;

/// `FS_Path::flRecurse` and `flNotif`.
pub const RECURSE: u32 = 1 << 0;
pub const NOTIFY: u32 = 1 << 1;

/// The parts one after another, cut at [`MAX_PATH`].
pub fn join(parts: &[&[u8]]) -> Vec<u8> {
    let mut path = Vec::with_capacity(parts.iter().map(|p| p.len()).sum::<usize>().min(MAX_PATH) + 1);
    for part in parts {
        path.extend_from_slice(&part[..part.len().min(MAX_PATH - path.len())]);
    }
    path
}

/// `m_Path` of an `FS_Path`: lower-case, with a backslash at the end unless it is empty.
pub fn folder(root: &[u8], add: &[u8]) -> Vec<u8> {
    let mut path = join(&[root, add]);
    if path.last().is_some_and(|&b| b != b'\\') && path.len() < MAX_PATH {
        path.push(b'\\');
    }
    path.make_ascii_lowercase();
    path
}

/// `FS_Path::_update`: the full path of `name` in `folder`.
pub fn update(folder: &[u8], name: &[u8]) -> Vec<u8> {
    let mut path = join(&[folder, name]);
    path.make_ascii_lowercase();
    path
}

/// What to pass to the constructor of an `FS_Path`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// Lower-case, such as `$game_data$`.
    pub id: Vec<u8>,
    pub root: Vec<u8>,
    pub add: Option<Vec<u8>>,
    pub def_ext: Option<Vec<u8>>,
    pub caption: Option<Vec<u8>>,
    pub flags: u32,
    /// False for `$fs_root$` itself, which old files do not list.
    pub scan: bool,
}

/// The game stops on this file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A line of 4095 characters or more.
    LongLine,
    /// Less than three fields after `=`. The line.
    MissingFields(Vec<u8>),
}

impl Error {
    pub fn message(&self) -> Vec<u8> {
        match self {
            Error::LongLine => b"fsgame.ltx has a line that is too long".to_vec(),
            Error::MissingFields(line) => [b"fsgame.ltx has a line with less than three fields: ", &line[..]].concat(),
        }
    }
}

/// Item `index` of `text`, cut to a buffer of `size` bytes and then trimmed (`_GetItem`).
fn item(text: &[u8], index: usize, separator: u8, size: usize) -> &[u8] {
    let part = text.split(|&b| b == separator).nth(index).unwrap_or(&[]);
    trim(&part[..part.len().min(size - 1)])
}

/// Reads `fsgame.ltx`. `game_folder` is the folder it is in, `known` finds the `m_Path` of a name
/// that exists already. `$build_copy$` is only of use with `-build`.
pub fn read_fsgame(
    text: &[u8],
    game_folder: &[u8],
    build_copy: bool,
    known: impl Fn(&[u8]) -> Option<Vec<u8>>,
) -> Result<Vec<Line>, Error> {
    let mut lines = Vec::new();
    let mut folders: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    let mut reader = Reader::new(text).map_err(|_| Error::LongLine)?;
    while !reader.eof() {
        let line = reader.r_string_buf(4096).map_err(|_| Error::LongLine)?;
        if line.first() == Some(&b';') {
            continue;
        }
        let id = item(line, 0, b'=', MAX_PATH + 1);
        if !build_copy && id == b"$build_copy$" {
            continue;
        }
        let fields = item(line, 1, b'=', 4096);
        let count = split_count(fields, b'|');
        if count < 3 {
            return Err(Error::MissingFields(line.to_vec()));
        }
        let yes = |i| matches!(item(fields, i, b'|', 16), b"on" | b"yes" | b"true" | b"1");
        let field = |i| (count > i).then(|| item(fields, i, b'|', MAX_PATH + 1).to_ascii_lowercase());

        let root = field(2).unwrap_or_default();
        let find = |folders: &BTreeMap<_, Vec<u8>>, name: &[u8]| known(name).or_else(|| folders.get(name).cloned());
        let mut found = find(&folders, &root);
        if found.is_none() && root == b"$fs_root$" {
            let path = folder(game_folder, b"");
            let line = Line {
                id: root.clone(),
                root: game_folder.to_vec(),
                add: None,
                def_ext: None,
                caption: None,
                flags: 0,
                scan: false,
            };
            lines.push(line);
            folders.insert(root.clone(), path.clone());
            found = Some(path);
        }
        let line = Line {
            id: id.to_ascii_lowercase(),
            root: found.unwrap_or(root),
            add: field(3),
            def_ext: field(4),
            caption: field(5),
            flags: if yes(0) { RECURSE } else { 0 } | if yes(1) { NOTIFY } else { 0 },
            scan: true,
        };
        if known(&line.id).is_none() {
            let path = folder(&line.root, line.add.as_deref().unwrap_or(&[]));
            folders.entry(line.id.clone()).or_insert(path);
        }
        lines.push(line);
    }
    Ok(lines)
}

/// The start of `LoadArchive`: the folder an archive's files go to, from `entry_point` in its
/// header. `None` if that does not start with `$`; the C++ stops the game then. (Without a
/// backslash the C++ reads on behind the text. Here nothing follows the folder.)
pub fn entry_point(text: &[u8], find: impl Fn(&[u8]) -> Option<Vec<u8>>) -> Option<Vec<u8>> {
    let (alias, rest): (&[u8], &[u8]) = if text.eq_ignore_ascii_case(b"gamedata") {
        (b"$fs_root$", b"gamedata\\")
    } else if text.first() == Some(&b'$') {
        let end = text.iter().position(|&b| b == b'\\').unwrap_or(text.len());
        (&text[..end], text.get(end + 1..).unwrap_or(&[]))
    } else {
        return None;
    };
    if alias.len() > 255 {
        return None;
    }
    Some(join(&[&find(alias).unwrap_or_default(), rest]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Vec<Line>, Error> {
        read_fsgame(text.as_bytes(), b"D:/Game", false, |n| (n == b"$app_root$").then(|| b"d:\\game\\bin\\".to_vec()))
    }

    #[test]
    fn folders() {
        assert_eq!(folder(b"C:/Game", b"Data"), b"c:/gamedata\\");
        assert_eq!(folder(b"a\\", b"b\\"), b"a\\b\\");
        assert_eq!(folder(b"", b""), b"");
        assert_eq!(folder(&[b'A'; 600], b"x"), [b'a'; MAX_PATH]);
        assert_eq!(update(b"a\\", b"B\\c.LTX"), b"a\\b\\c.ltx");
    }

    #[test]
    fn a_usual_file() {
        let v = read("; text\r\n$Game_Data$ = true| No |$fs_root$|GameData\\\r\n$s$=1|on|$game_data$|S\\| *.Scr |Cap\r\n$build_copy$=x").unwrap();
        assert_eq!(v.len(), 3);
        assert_eq!((&v[0].id[..], &v[0].root[..], v[0].scan), (&b"$fs_root$"[..], &b"D:/Game"[..], false));
        assert_eq!((&v[1].id[..], &v[1].root[..], v[1].flags), (&b"$game_data$"[..], &b"d:/game\\"[..], RECURSE));
        assert_eq!((v[1].add.as_deref(), &v[1].def_ext), (Some(&b"gamedata\\"[..]), &None));
        assert_eq!((&v[2].root[..], v[2].flags), (&b"d:/game\\gamedata\\"[..], RECURSE | NOTIFY));
        assert_eq!((v[2].def_ext.as_deref(), v[2].caption.as_deref()), (Some(&b"*.scr"[..]), Some(&b"cap"[..])));
    }

    #[test]
    fn odd_lines() {
        // an empty field ends the count, but not the search for a field
        let v = read("$a$=true|false|$app_root$||x|y").unwrap();
        assert_eq!((&v[0].root[..], v[0].add.as_deref(), &v[0].def_ext), (&b"d:\\game\\bin\\"[..], Some(&b""[..]), &None));
        assert_eq!(read("$a$=true||x"), Err(Error::MissingFields(b"$a$=true||x".to_vec())));
        assert_eq!(read("just text"), Err(Error::MissingFields(b"just text".to_vec())));
        assert_eq!(read(&"x".repeat(4095)), Err(Error::LongLine));
        // the first of two lines stays
        let v = read("$a$=0|0|one\n$a$=0|0|two\n$b$=0|0|$a$").unwrap();
        assert_eq!(v[2].root, b"one\\");
    }

    #[test]
    fn entry_points() {
        let find = |n: &[u8]| (n == b"$fs_root$").then(|| b"d:\\".to_vec());
        assert_eq!(entry_point(b"GameData", find).unwrap(), b"d:\\gamedata\\");
        assert_eq!(entry_point(b"$fs_root$\\a\\b\\", find).unwrap(), b"d:\\a\\b\\");
        assert_eq!(entry_point(b"$none$\\a\\", find).unwrap(), b"a\\");
        assert_eq!(entry_point(b"$fs_root$", find).unwrap(), b"d:\\");
        assert_eq!(entry_point(b"x", find), None);
    }
}
