//! The Makefile rules that `flatc -M` prints.

use std::path::{Path, PathBuf};

const MAX_LINE: usize = 80;

/// The rule that `targets` depend on `sources`, wrapped as upstream does.
///
/// Sources below `base` are written relative to it.
pub fn make_rule(targets: &[PathBuf], sources: &[PathBuf], base: &Path) -> String {
    let mut words: Vec<String> = targets.iter().map(|path| escape(path)).collect();
    if let Some(last) = words.last_mut() {
        last.push(':');
    }
    let mut sources: Vec<&Path> = sources
        .iter()
        .map(|path| path.strip_prefix(base).unwrap_or(path))
        .collect();
    sources.sort();
    sources.dedup();
    words.extend(sources.into_iter().map(escape));

    let mut rule = String::new();
    let mut line = String::new();
    for word in words {
        if line.is_empty() {
            line = word;
        } else if line.len() + 1 + word.len() + 2 < MAX_LINE {
            line.push(' ');
            line.push_str(&word);
        } else {
            rule.push_str(&line);
            rule.push_str(" \\\n");
            line = format!(" {word}");
        }
    }
    rule.push_str(&line);
    rule
}

/// A path as make reads it.
fn escape(path: &Path) -> String {
    let path = path.to_string_lossy();
    path.replace('$', "$$")
        .replace('#', "\\#")
        .replace(' ', "\\ ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn wraps_like_upstream() {
        // Arrange
        let targets = paths(&["out/monster_test_generated.rs"]);
        let sources = paths(&[
            "/tests/include_test/include_test1.fbs",
            "/tests/include_test/sub/include_test2.fbs",
            "/tests/monster_test.fbs",
        ]);

        // Act
        let rule = make_rule(&targets, &sources, Path::new("/tests"));

        // Assert
        assert_eq!(
            rule,
            "out/monster_test_generated.rs: include_test/include_test1.fbs \\\n \
             include_test/sub/include_test2.fbs monster_test.fbs"
        );
    }

    #[test]
    fn escapes_what_make_would_split() {
        // Arrange
        let targets = paths(&["my out/a.rs"]);

        // Act
        let rule = make_rule(&targets, &paths(&["/x/$a.fbs"]), Path::new("/y"));

        // Assert
        assert_eq!(rule, "my\\ out/a.rs: /x/$$a.fbs");
    }
}
