//! The files that a shader is made of, for the checksum of its source (`ShaderSourceCRC.cpp`).

use crate::core_code::text;

/// `string_path`
pub const PATH: usize = 260;
/// Longer lines are passed over.
const LINE: usize = 4096;

/// The next file that a shader includes, in small letters, and moves `at` behind its line. The name is empty for
/// `#include <name>`.
///
/// Nearly all of a shader is passed over by its first letter. The C++ copies and trims each line.
pub fn next_include(source: &[u8], at: &mut usize) -> Option<Vec<u8>> {
    let is_end = |c: &u8| matches!(c, b'\r' | b'\n');
    while *at < source.len() {
        let rest = &source[*at..];
        let length = rest.iter().position(is_end).unwrap_or(rest.len());
        let ends = rest[length..].iter().take_while(|c| is_end(c)).count();
        *at += length + ends;
        if length < LINE {
            if let Some(name) = included(&rest[..length]) {
                return Some(name);
            }
        }
    }
    None
}

/// The file that a line includes
fn included(line: &[u8]) -> Option<Vec<u8>> {
    let is_space = |c: &u8| (1..=b' ').contains(c);
    let line = &line[line.iter().take_while(|c| is_space(c)).count()..];
    if line.first() != Some(&b'#') {
        return None;
    }
    let line = line.split(|&c| c == 0).next()?;
    if !line.windows(8).any(|w| w == b"#include") {
        return None;
    }
    let name = line.split(|&c| c == b'"').nth(1).unwrap_or(&[]);
    let name = &name[..name.len().min(PATH - 1)];
    let name = &name[name.iter().take_while(|c| is_space(c)).count()..];
    Some(name[..text::trimmed_len(name)].to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn includes() {
        let source = b"// \"a\"\r\n  #include \"Common.H\" // \"x\"\n\n\t#include <b.h>\n#define a\n#include \" c.h \"";
        let (mut at, mut names) = (0, Vec::new());
        while let Some(name) = next_include(source, &mut at) {
            names.push(name);
        }
        assert_eq!(names, [&b"common.h"[..], b"", b"c.h"]);
        assert_eq!(at, source.len());
    }
}
