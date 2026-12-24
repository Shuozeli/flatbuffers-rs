//! The functions for files, paths and names of `util.h`, with the results of
//! upstream's `util.cpp` (Apache-2.0).

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;

const SEPARATOR: u8 = b'/';

fn as_path(path: &[u8]) -> &Path {
    Path::new(OsStr::from_bytes(path))
}

fn is_separator(byte: &u8) -> bool {
    matches!(byte, b'/' | b'\\')
}

/// `StripExtension`.
pub fn strip_extension(path: &[u8]) -> &[u8] {
    let dot = path.iter().rposition(|&byte| byte == b'.');
    dot.map_or(path, |dot| &path[..dot])
}

/// `GetExtension`.
pub fn extension(path: &[u8]) -> &[u8] {
    let dot = path.iter().rposition(|&byte| byte == b'.');
    dot.map_or(&[], |dot| &path[dot + 1..])
}

/// `StripPath`.
pub fn file_name(path: &[u8]) -> &[u8] {
    let separator = path.iter().rposition(is_separator);
    separator.map_or(path, |separator| &path[separator + 1..])
}

/// `StripFileName`.
pub fn directory(path: &[u8]) -> &[u8] {
    let separator = path.iter().rposition(is_separator);
    separator.map_or(&[], |separator| &path[..separator])
}

/// `ConCatPathFileName`.
pub fn join(directory: &[u8], name: &[u8]) -> Vec<u8> {
    let mut path = directory.to_vec();
    match path.last_mut() {
        Some(last) if is_separator(last) => *last = SEPARATOR,
        Some(_) => path.push(SEPARATOR),
        None => {}
    }
    path.extend(name);
    if path.starts_with(b"./") {
        path.drain(..2);
    }
    path
}

/// `PosixPath`.
pub fn posix(path: &[u8]) -> Vec<u8> {
    let bytes = path.iter();
    bytes
        .map(|&byte| if byte == b'\\' { SEPARATOR } else { byte })
        .collect()
}

/// `AbsolutePath`: the path itself if it does not exist.
pub fn absolute(path: &[u8]) -> Vec<u8> {
    match std::fs::canonicalize(as_path(path)) {
        Ok(path) => path.into_os_string().as_bytes().to_vec(),
        Err(_) => path.to_vec(),
    }
}

/// `RelativeToRootPath`: relative to `project`, after `//`.
pub fn relative_to_root(project: &[u8], path: &[u8]) -> Vec<u8> {
    let mut project = posix(&absolute(project));
    if project.last() != Some(&SEPARATOR) {
        project.push(SEPARATOR);
    }
    let path = posix(&absolute(path));
    let equal = project.iter().zip(&path).take_while(|(a, b)| a == b);
    let equal = &project[..equal.count()];
    let common = equal.iter().rposition(|&byte| byte == SEPARATOR);
    let common = common.unwrap_or(0);
    // The last separator is no directory.
    let separators = project[common..].iter().filter(|&&byte| byte == SEPARATOR);
    let levels = separators.count().saturating_sub(1);

    let mut result = b"//".to_vec();
    result.extend(b"../".repeat(levels));
    result.extend(path.get(common + 1..).unwrap_or_default());
    result
}

/// `EnsureDirExists`. It does not say whether that worked.
pub fn create_directories(path: &[u8]) {
    let mut builder = std::fs::DirBuilder::new();
    // Upstream has no way to report an error, and a caller sees it as soon as
    // it writes a file.
    let _ = builder.recursive(true).mode(0o750).create(as_path(path));
}

/// `LoadFile`. Text and binary files are the same here.
pub fn load(path: &[u8]) -> Option<Vec<u8>> {
    std::fs::read(as_path(path)).ok()
}

/// `SaveFile`.
pub fn save(path: &[u8], content: &[u8]) -> bool {
    std::fs::write(as_path(path), content).is_ok()
}

/// `FileExists`: whether it can be opened.
pub fn exists(path: &[u8]) -> bool {
    std::fs::File::open(as_path(path)).is_ok()
}

pub fn is_directory(path: &[u8]) -> bool {
    as_path(path).is_dir()
}

/// `RemoveStringQuotes`.
pub fn strip_quotes(text: &[u8]) -> &[u8] {
    match text {
        [first @ (b'"' | b'\''), inner @ .., last] if first == last => inner,
        _ => text,
    }
}

pub fn environment_variable(name: &[u8]) -> Option<Vec<u8>> {
    let value = std::env::var_os(OsStr::from_bytes(name))?;
    Some(value.as_bytes().to_vec())
}

// ---------------------------------------------------------------------------
// Names
// ---------------------------------------------------------------------------

/// `enum class Case`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Case {
    Unknown,
    UpperCamel,
    LowerCamel,
    Snake,
    ScreamingSnake,
    AllUpper,
    AllLower,
    Dasher,
    Keep,
    Snake2,
}

impl Case {
    pub fn from_number(number: i32) -> Self {
        match number {
            1 => Self::UpperCamel,
            2 => Self::LowerCamel,
            3 => Self::Snake,
            4 => Self::ScreamingSnake,
            5 => Self::AllUpper,
            6 => Self::AllLower,
            7 => Self::Dasher,
            8 => Self::Keep,
            9 => Self::Snake2,
            _ => Self::Unknown,
        }
    }
}

/// `ConvertCase`.
pub fn convert_case(name: &[u8], output: Case, input: Case) -> Vec<u8> {
    if output == Case::Keep {
        return name.to_vec();
    }
    let name = match input {
        Case::LowerCamel | Case::UpperCamel => snake_case(name),
        Case::Dasher => {
            let bytes = name.iter();
            bytes
                .map(|&byte| if byte == b'-' { b'_' } else { byte })
                .collect()
        }
        _ => name.to_vec(),
    };
    match output {
        Case::UpperCamel => camel_case(&name, true),
        Case::LowerCamel => camel_case(&name, false),
        Case::ScreamingSnake => snake_case(&name).to_ascii_uppercase(),
        Case::AllUpper => name.to_ascii_uppercase(),
        Case::AllLower => name.to_ascii_lowercase(),
        Case::Dasher => dasher_case(&name),
        Case::Snake2 => snake_case_2(&name),
        Case::Unknown | Case::Snake | Case::Keep => name,
    }
}

fn camel_case(name: &[u8], is_upper: bool) -> Vec<u8> {
    let mut result = Vec::with_capacity(name.len());
    let mut bytes = name.iter().copied().enumerate().peekable();
    while let Some((index, byte)) = bytes.next() {
        match (index, byte) {
            (0, b'_') => {
                result.push(byte);
                let letter = bytes.next_if(|(_, next)| next.is_ascii_alphabetic());
                result.extend(letter.map(|(_, letter)| letter.to_ascii_uppercase()));
            }
            (0, _) if is_upper => result.push(byte.to_ascii_uppercase()),
            (0, _) => result.push(byte.to_ascii_lowercase()),
            (_, b'_') => match bytes.next() {
                Some((_, next)) => result.push(next.to_ascii_uppercase()),
                None => result.push(byte),
            },
            _ => result.push(byte),
        }
    }
    result
}

fn snake_case(name: &[u8]) -> Vec<u8> {
    let mut result = Vec::with_capacity(name.len());
    let mut previous: Option<u8> = None;
    for &byte in name {
        let starts_word = byte != b'_'
            && !byte.is_ascii_lowercase()
            && previous.is_some_and(|previous| {
                previous.is_ascii_lowercase()
                    || (previous.is_ascii_digit() && !byte.is_ascii_digit())
            });
        if starts_word {
            result.push(b'_');
        }
        result.push(byte.to_ascii_lowercase());
        previous = Some(byte);
    }
    result
}

fn dasher_case(name: &[u8]) -> Vec<u8> {
    let mut result = Vec::with_capacity(name.len());
    let mut previous = None;
    for (index, &byte) in name.iter().enumerate() {
        let is_before_digit = name.get(index + 1).is_some_and(u8::is_ascii_digit);
        if byte != b'_' {
            result.push(byte);
        } else if previous.is_some_and(|previous| previous != SEPARATOR) && !is_before_digit {
            result.push(b'-');
        }
        previous = Some(byte);
    }
    result
}

/// `foo_bar_123baz_456` becomes `foo_bar123_baz456`.
fn snake_case_2(name: &[u8]) -> Vec<u8> {
    let mut result = Vec::with_capacity(name.len());
    for (index, &byte) in name.iter().enumerate() {
        let next = name.get(index + 1);
        if byte == b'_' && next.is_some_and(u8::is_ascii_digit) {
            continue;
        }
        result.push(byte);
        if byte.is_ascii_digit() && next.is_some_and(u8::is_ascii_lowercase) {
            result.push(b'_');
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_converted_like_upstream() {
        // Arrange
        let cases = [
            (
                "the_quick_fox",
                Case::Snake,
                Case::UpperCamel,
                "TheQuickFox",
            ),
            ("_the_fox_", Case::Snake, Case::LowerCamel, "_TheFox_"),
            (
                "theQuick2Fox",
                Case::LowerCamel,
                Case::Snake,
                "the_quick_2_fox",
            ),
            (
                "ThisExample3",
                Case::UpperCamel,
                Case::Dasher,
                "this-example3",
            ),
            (
                "foo_bar_123baz_456",
                Case::Snake,
                Case::Snake2,
                "foo_bar123_baz456",
            ),
        ];

        // Act
        let names = cases.map(|(name, input, output, _)| {
            String::from_utf8(convert_case(name.as_bytes(), output, input)).unwrap()
        });

        // Assert
        assert_eq!(names, cases.map(|(_, _, _, expected)| expected));
    }

    #[test]
    fn paths_accept_both_separators() {
        // Arrange
        let path = b"one\\two/three.tar.gz";

        // Act
        let parts = (directory(path), file_name(path), extension(path));

        // Assert
        assert_eq!(parts, (&b"one\\two"[..], &b"three.tar.gz"[..], &b"gz"[..]));
        assert_eq!(join(b"one\\", b"two"), b"one/two");
        assert_eq!(join(b"./", b"two"), b"two");
    }

    #[test]
    fn a_path_outside_of_the_project_goes_up() {
        // Arrange
        let project = tempfile::tempdir().unwrap();
        for name in ["a/b", "c"] {
            std::fs::create_dir_all(project.path().join(name)).unwrap();
        }
        let path = |name| project.path().join(name).into_os_string().into_vec();

        // Act
        let relative = relative_to_root(&path("a/b"), &path("c"));

        // Assert
        assert_eq!(relative, b"//../../c");
    }

    use std::os::unix::ffi::OsStringExt;
}
