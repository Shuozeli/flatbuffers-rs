//! Reads schemas one after the other into one set of declarations, as the
//! `Parser` class of upstream does.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

use flatc_rs_schema::resolved::ResolvedSchema;

use crate::analyzer;
use crate::compiler::{
    merge_schemas, posix_path, CompilerError, IncludeResolver, NativeFileSystem, ParsedFile,
    SchemaFileSystem,
};
use crate::idl_lexer::{Lexer, Token};

/// The schemas that were read so far.
#[derive(Default)]
pub struct SchemaSession {
    /// In dependency order, for one source after the other.
    files: Vec<ParsedFile>,
    /// The paths of the sources that were added, without their includes.
    sources: Vec<PathBuf>,
}

impl SchemaSession {
    pub fn new() -> Self {
        Self::default()
    }

    /// Read `source` in addition to what was read before, and return all
    /// declarations. After an error the session is as it was before.
    ///
    /// Later sources can include one with a `path` by its file name, even if
    /// there is no such file. A path that was read before is not read again.
    /// The root type, file identifier and file extension are kept until a
    /// source declares another one. `include_path` returns the include path
    /// with an index, and is not asked for more of them than needed.
    pub fn add(
        &mut self,
        source: &[u8],
        path: Option<&Path>,
        include_path: &dyn Fn(usize) -> Option<PathBuf>,
    ) -> Result<ResolvedSchema, CompilerError> {
        let entry = match path {
            Some(path) => std::path::absolute(path).map_err(|source| CompilerError::IoError {
                path: path.to_path_buf(),
                source,
            })?,
            // In a directory of its own, so that includes are only found in
            // the include paths.
            None => PathBuf::from(format!("<input {}>", self.sources.len() + 1)).join("schema.fbs"),
        };
        let mut resolver = IncludeResolver {
            file_system: &SessionFileSystem {
                entry: &entry,
                source,
                earlier: &self.sources,
            },
            include_path,
            parsed_files: Vec::new(),
            dependencies: HashMap::new(),
            seen: self.files.iter().map(|file| file.path.clone()).collect(),
            contents: HashMap::new(),
        };
        resolver.resolve_file(&entry, &posix_path(&entry), 0)?;
        let added = resolver.parsed_files;

        let mut merged = merge_schemas(self.files.iter().chain(&added));
        let earlier: HashSet<&PathBuf> = self.sources.iter().collect();
        for file in self.files.iter().rev() {
            if !earlier.contains(&file.path) {
                continue;
            }
            let (schema, state) = (&mut merged.schema, &mut merged.state);
            if state.root_type_name.is_none() {
                state.root_type_name.clone_from(&file.state.root_type_name);
                state
                    .root_type_namespace
                    .clone_from(&file.state.root_type_namespace);
            }
            if schema.file_ident.is_none() {
                schema.file_ident.clone_from(&file.schema.file_ident);
            }
            if schema.file_ext.is_none() {
                schema.file_ext.clone_from(&file.schema.file_ext);
            }
        }
        let schema = analyzer::analyze(merged)?;
        self.files.extend(added);
        self.sources.push(entry);
        Ok(schema)
    }
}

/// The files on disk, and a source that is not or need not be one.
struct SessionFileSystem<'a> {
    entry: &'a Path,
    source: &'a [u8],
    earlier: &'a [PathBuf],
}

impl SchemaFileSystem for SessionFileSystem<'_> {
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        if path == self.entry || self.earlier.iter().any(|earlier| earlier == path) {
            return Ok(path.to_path_buf());
        }
        // An empty path is the current directory.
        let is_empty = path.as_os_str().is_empty();
        NativeFileSystem.canonicalize(if is_empty { Path::new(".") } else { path })
    }

    fn exists(&self, path: &Path) -> bool {
        NativeFileSystem.exists(path)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        if path == self.entry {
            return Ok(self.source.to_vec());
        }
        NativeFileSystem.read(path)
    }

    fn find_in_memory(&self, name: &str) -> Option<PathBuf> {
        let name = Path::new(name).file_name()?;
        let mut paths = self.earlier.iter();
        paths.find(|path| path.file_name() == Some(name)).cloned()
    }
}

/// Where the JSON object starts that may follow the declarations in `source`.
pub fn json_start(source: &[u8]) -> Result<Option<usize>, String> {
    let mut lexer = Lexer::new(source, true)?;
    let mut depth = 0_usize;
    let mut starts_declaration = true;
    while lexer.token != Token::Eof {
        if lexer.is(b'{') {
            if starts_declaration {
                return Ok(Some(lexer.start));
            }
            depth += 1;
        } else if lexer.is(b'}') {
            depth = depth.saturating_sub(1);
        }
        starts_declaration = depth == 0 && (lexer.is(b';') || lexer.is(b'}'));
        lexer.next()?;
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::{json_start, SchemaSession};
    use std::path::{Path, PathBuf};

    const NO_PATHS: fn(usize) -> Option<PathBuf> = |_| None;

    #[test]
    fn a_later_source_uses_the_types_and_the_root_of_an_earlier_one() {
        // Arrange
        let mut session = SchemaSession::new();
        session
            .add(b"table A { x:int; } root_type A;", None, &NO_PATHS)
            .unwrap();

        // Act
        let schema = session.add(b"table B { a:A; }", None, &NO_PATHS).unwrap();

        // Assert
        let names: Vec<_> = schema.objects.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(names, ["A", "B"]);
        assert_eq!(schema.root_table_index, Some(0));
    }

    #[test]
    fn a_source_that_fails_leaves_nothing_behind() {
        // Arrange
        let mut session = SchemaSession::new();
        let failed = session.add(b"table A { x:Missing; }", None, &NO_PATHS);

        // Act
        let schema = session.add(b"table A { x:int; }", None, &NO_PATHS).unwrap();

        // Assert
        assert!(failed.is_err());
        assert_eq!(schema.objects.len(), 1);
    }

    #[test]
    fn a_source_in_memory_can_be_included_by_its_file_name() {
        // Arrange
        let mut session = SchemaSession::new();
        let path = Path::new("not/on/disk/imported.fbs");
        session.add(b"table A {}", Some(path), &NO_PATHS).unwrap();

        // Act
        let schema = session.add(
            b"include \"imported.fbs\"; table B { a:A; }",
            None,
            &NO_PATHS,
        );

        // Assert
        assert_eq!(schema.unwrap().objects.len(), 2);
    }

    #[test]
    fn json_starts_where_no_declaration_can() {
        // Arrange
        let sources = [
            "table A { x:int; } root_type A; { x: 1 }",
            "// { \n {}",
            "enum E:byte { X }",
        ];

        // Act
        let starts = sources.map(|source| json_start(source.as_bytes()).unwrap());

        // Assert
        assert_eq!(starts, [Some(32), Some(7), None]);
    }
}
