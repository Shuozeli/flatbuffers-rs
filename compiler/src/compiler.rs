use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use crate::analyzer;
use crate::bfbs;
use crate::error::AnalyzeError;
use crate::parser::{Declaration, FbsParser, ParseOutput, ParserState};
use crate::schema;
use crate::schema::resolved::ResolvedSchema;

// ---------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------

#[derive(Debug, thiserror::Error)]
pub enum CompilerError {
    #[error("file not found: {0}")]
    FileNotFound(PathBuf),

    #[error("I/O error reading {path}: {source}")]
    IoError {
        path: PathBuf,
        source: std::io::Error,
    },

    #[error("parse error in {file}: {message}")]
    ParseError { file: PathBuf, message: String },

    #[error("include not found: '{include}' (referenced from {from})")]
    IncludeNotFound { include: String, from: PathBuf },

    #[error("include path traversal: '{include}' resolves to {resolved} which is outside all allowed search roots (referenced from {from})")]
    PathTraversal {
        include: String,
        resolved: PathBuf,
        from: PathBuf,
    },

    #[error("absolute include path not allowed: '{include}' (referenced from {from})")]
    AbsoluteIncludePath { include: String, from: PathBuf },

    #[error("include depth limit exceeded ({depth} levels) while processing {file}")]
    IncludeDepthLimit { depth: usize, file: PathBuf },

    #[error("invalid binary schema {file}: {message}")]
    BinarySchema { file: PathBuf, message: String },

    #[error("included file limit exceeded: {count} files exceeds limit of {limit}")]
    IncludedFileLimit { count: usize, limit: usize },

    #[error("invalid virtual file path '{path}': {reason}")]
    InvalidVirtualPath { path: PathBuf, reason: String },

    #[error("duplicate virtual file path after normalization: {path}")]
    DuplicateVirtualPath { path: PathBuf },

    #[error("semantic error: {0}")]
    AnalyzeError(#[from] AnalyzeError),
}

#[derive(Debug, Clone, Default)]
pub struct CompilerOptions {
    /// Search paths for include directives (like flatc -I).
    pub include_paths: Vec<PathBuf>,
    /// Do not look at `root_type` statements, for a root type that is chosen
    /// later (like `flatc --root-type`).
    pub ignore_root_type: bool,
}

/// One source file in an in-memory schema filesystem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualFile {
    pub path: PathBuf,
    pub source: String,
}

impl VirtualFile {
    pub fn new(path: impl Into<PathBuf>, source: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            source: source.into(),
        }
    }
}

/// Result of compiling one or more .fbs files.
#[derive(Debug)]
pub struct CompilationResult {
    /// The fully resolved schema.
    pub schema: ResolvedSchema,
}

/// Result of compiling one direct input and its transitive include closure.
#[derive(Debug)]
pub struct InputCompilationResult {
    /// Canonical path of the direct input file.
    pub input_file: PathBuf,
    /// Canonical paths of the direct input and its transitive includes.
    ///
    /// Files are ordered with dependencies before the files that include them.
    /// Build-system integrations can use this list for precise change tracking.
    pub source_files: Vec<PathBuf>,
    /// The fully resolved schema for this input and its includes.
    pub schema: ResolvedSchema,
    /// The JSON object after the declarations of the input, if it has one. The
    /// declarations are blank, so that line numbers are right. It is not
    /// checked.
    pub json: Option<Vec<u8>>,
}

// ---------------------------------------------------------------------------
// Internal types
// ---------------------------------------------------------------------------

pub(crate) struct ParsedFile {
    pub path: PathBuf,
    pub schema: schema::Schema,
    pub state: ParserState,
    /// The canonical path and the `include` statement of every file it includes.
    includes: Vec<(String, String)>,
    /// The path before it was made canonical.
    opened_path: String,
    /// The canonical path and the text of every `include` statement, in order.
    include_order: Vec<(PathBuf, String)>,
    /// Upstream's hash of the name and the contents.
    hash: u64,
    /// See [`InputCompilationResult::json`].
    json: Option<Vec<u8>>,
}

struct ResolvedFiles {
    parsed_files: Vec<ParsedFile>,
    input_files: Vec<PathBuf>,
}

// ---------------------------------------------------------------------------
// Compile
// ---------------------------------------------------------------------------

/// Compile one or more .fbs files into a resolved schema.
///
/// Resolves include directives, merges all schemas, and runs semantic analysis.
pub fn compile(
    input_files: &[PathBuf],
    options: &CompilerOptions,
) -> Result<CompilationResult, CompilerError> {
    let resolved = resolve_files(input_files, options)?;
    let files = files_in_order(&resolved.input_files, &resolved.parsed_files);
    let schema = analyze_files(&files, options)?;

    Ok(CompilationResult { schema })
}

/// Merge and analyze files with their includes in front of them.
fn analyze_files(
    files: &[(&ParsedFile, bool)],
    options: &CompilerOptions,
) -> Result<ResolvedSchema, CompilerError> {
    let mut merged = merge_schemas(files.iter().copied());
    if options.ignore_root_type {
        let declarations = &mut merged.state.declarations;
        declarations.retain(|declaration| !matches!(declaration, Declaration::RootType(_)));
    }
    Ok(analyzer::analyze(merged)?)
}

/// The `entries` and their includes in the order in which upstream reads them,
/// and whether each one is an entry.
fn files_in_order<'a>(
    entries: &[PathBuf],
    parsed_files: &'a [ParsedFile],
) -> Vec<(&'a ParsedFile, bool)> {
    let by_path = parsed_files
        .iter()
        .map(|file| (file.path.as_path(), file))
        .collect();
    let mut seen = HashSet::new();
    let mut files = Vec::new();
    for entry in entries {
        add_with_includes(entry, true, &by_path, &mut seen, &mut files);
    }
    files
}

fn add_with_includes<'a>(
    path: &Path,
    is_entry: bool,
    by_path: &HashMap<&'a Path, &'a ParsedFile>,
    seen: &mut HashSet<&'a Path>,
    files: &mut Vec<(&'a ParsedFile, bool)>,
) {
    let Some(file) = by_path.get(path) else {
        return;
    };
    if !seen.insert(file.path.as_path()) {
        return;
    }
    for (included, _) in &file.include_order {
        add_with_includes(included, false, by_path, seen, files);
    }
    files.push((*file, is_entry));
}

/// Compile each direct input against only its transitive include closure.
///
/// All files are parsed once, even when direct inputs share includes. Unlike
/// [`compile`], independent direct inputs are not merged before analysis, so
/// their root metadata and declarations cannot affect each other.
///
/// A binary schema (`.bfbs`) is one input without includes.
pub fn compile_inputs(
    input_files: &[PathBuf],
    options: &CompilerOptions,
) -> Result<Vec<InputCompilationResult>, CompilerError> {
    let is_binary = |file: &&PathBuf| file.extension().is_some_and(|ext| ext == "bfbs");
    let sources: Vec<PathBuf> = input_files
        .iter()
        .filter(|file| !is_binary(file))
        .cloned()
        .collect();
    let mut compiled = compile_sources(&sources, options)?.into_iter();
    let mut results = Vec::with_capacity(input_files.len());
    for file in input_files {
        if is_binary(&file) {
            results.push(read_binary_schema(file)?);
        } else {
            results.extend(compiled.next());
        }
    }
    Ok(results)
}

/// Read a binary schema. All its types belong to it, wherever they were
/// declared, so code is generated for all of them, as upstream does.
fn read_binary_schema(file: &Path) -> Result<InputCompilationResult, CompilerError> {
    let path =
        std::fs::canonicalize(file).map_err(|_| CompilerError::FileNotFound(file.to_path_buf()))?;
    let bytes = std::fs::read(&path).map_err(|source| CompilerError::IoError {
        path: path.clone(),
        source,
    })?;
    let mut schema =
        bfbs::deserialize_resolved_schema(&bytes).map_err(|error| CompilerError::BinarySchema {
            file: path.clone(),
            message: error.to_string(),
        })?;
    let name = path.to_string_lossy().into_owned();
    for object in &mut schema.objects {
        object.declaration_file = Some(name.clone());
        for field in &mut object.fields {
            // Binary schemas have only the number of an enum default.
            let enum_def = field
                .type_
                .index
                .filter(|_| field.type_.base_type.is_scalar())
                .and_then(|index| schema.enums.get(usize::try_from(index).ok()?));
            field.default_string = field.default_string.take().or_else(|| {
                let default = field.default_integer?;
                let mut values = enum_def?.values.iter();
                let value = values.find(|value| value.value == default)?;
                Some(value.name.clone())
            });
        }
    }
    for enum_def in &mut schema.enums {
        enum_def.declaration_file = Some(name.clone());
    }
    for service in &mut schema.services {
        service.declaration_file = Some(name.clone());
    }
    schema.fbs_files = vec![schema::SchemaFile {
        filename: Some(name),
        opened_path: posix_path(file),
        ..Default::default()
    }];
    Ok(InputCompilationResult {
        input_file: path.clone(),
        source_files: vec![path],
        schema,
        json: None,
    })
}

fn compile_sources(
    input_files: &[PathBuf],
    options: &CompilerOptions,
) -> Result<Vec<InputCompilationResult>, CompilerError> {
    let resolved = resolve_files(input_files, options)?;
    let mut results = Vec::with_capacity(resolved.input_files.len());

    for input_file in &resolved.input_files {
        let files = files_in_order(std::slice::from_ref(input_file), &resolved.parsed_files);
        results.push(InputCompilationResult {
            input_file: input_file.clone(),
            source_files: files.iter().map(|(file, _)| file.path.clone()).collect(),
            schema: analyze_files(&files, options)?,
            json: files.last().and_then(|(file, _)| file.json.clone()),
        });
    }

    Ok(results)
}

fn resolve_files(
    input_files: &[PathBuf],
    options: &CompilerOptions,
) -> Result<ResolvedFiles, CompilerError> {
    resolve_files_with(input_files, options, &NativeFileSystem)
}

fn resolve_files_with<F: SchemaFileSystem>(
    input_files: &[PathBuf],
    options: &CompilerOptions,
    file_system: &F,
) -> Result<ResolvedFiles, CompilerError> {
    // Build include search paths: user-supplied paths + parent dirs of input files.
    let mut include_paths = options.include_paths.clone();
    for file in input_files {
        if let Some(parent) = file.parent() {
            let dir = if parent.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                parent.to_path_buf()
            };
            if !include_paths.contains(&dir) {
                include_paths.push(dir);
            }
        }
    }

    let mut resolver = IncludeResolver {
        file_system,
        include_path: &|index| include_paths.get(index).cloned(),
        parsed_files: Vec::new(),
        seen: HashSet::new(),
        contents: HashMap::new(),
    };

    // Parse each input file and its transitive includes.
    let mut canonical_inputs = Vec::with_capacity(input_files.len());
    for file in input_files {
        canonical_inputs.push(resolver.resolve_file(file, &posix_path(file), 0)?);
    }

    Ok(ResolvedFiles {
        parsed_files: resolver.parsed_files,
        input_files: canonical_inputs,
    })
}

/// Compile a single source string (no include resolution).
///
/// Useful for testing and programmatic use when includes are not needed.
pub fn compile_single(source: &str) -> Result<CompilationResult, CompilerError> {
    let parser = FbsParser::new(source).with_file_name("<input>".to_string());
    let output = parser.parse().map_err(|e| CompilerError::ParseError {
        file: PathBuf::from("<input>"),
        message: e.to_string(),
    })?;

    let schema = analyzer::analyze(output)?;
    Ok(CompilationResult { schema })
}

/// Compile an entry schema and its transitive includes from an in-memory
/// filesystem.
///
/// Paths are normalized lexically and must be relative to the virtual root.
/// Include resolution uses the same traversal, depth, and file-count
/// rules as [`compile`].
pub fn compile_virtual(
    entry_file: &Path,
    files: &[VirtualFile],
    options: &CompilerOptions,
) -> Result<CompilationResult, CompilerError> {
    let file_system = VirtualFileSystem::new(files)?;
    let entry_file = normalize_virtual_file_path(entry_file)?;
    let include_paths = options
        .include_paths
        .iter()
        .map(|path| {
            normalize_virtual_path(path).map_err(|reason| invalid_virtual_path(path, reason))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let options = CompilerOptions {
        include_paths,
        ignore_root_type: options.ignore_root_type,
    };
    let resolved = resolve_files_with(&[entry_file], &options, &file_system)?;
    let files = files_in_order(&resolved.input_files, &resolved.parsed_files);
    let schema = analyze_files(&files, &options)?;

    Ok(CompilationResult { schema })
}

// ---------------------------------------------------------------------------
// Include resolver
// ---------------------------------------------------------------------------

pub(crate) trait SchemaFileSystem {
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf>;
    fn exists(&self, path: &Path) -> bool;
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;

    /// Whether an include can only find files below the directory of the
    /// including file and the include paths.
    fn confines_includes(&self) -> bool {
        false
    }

    /// The path of a file that is known under `name` wherever it is included
    /// from.
    fn find_in_memory(&self, _name: &str) -> Option<PathBuf> {
        None
    }
}

pub(crate) struct NativeFileSystem;

impl SchemaFileSystem for NativeFileSystem {
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        std::fs::canonicalize(path)
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }
}

struct VirtualFileSystem {
    files: HashMap<PathBuf, String>,
    directories: HashSet<PathBuf>,
}

impl VirtualFileSystem {
    fn new(files: &[VirtualFile]) -> Result<Self, CompilerError> {
        let mut sources = HashMap::with_capacity(files.len());
        let mut directories = HashSet::new();
        directories.insert(PathBuf::new());

        for file in files {
            let path = normalize_virtual_file_path(&file.path)?;
            if sources.insert(path.clone(), file.source.clone()).is_some() {
                return Err(CompilerError::DuplicateVirtualPath { path });
            }

            let mut parent = path.parent();
            while let Some(directory) = parent {
                directories.insert(directory.to_path_buf());
                if directory.as_os_str().is_empty() {
                    break;
                }
                parent = directory.parent();
            }
        }

        Ok(Self {
            files: sources,
            directories,
        })
    }
}

impl SchemaFileSystem for VirtualFileSystem {
    fn confines_includes(&self) -> bool {
        true
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        let normalized = normalize_virtual_path(path)
            .map_err(|reason| io::Error::new(io::ErrorKind::InvalidInput, reason))?;
        if self.files.contains_key(&normalized) || self.directories.contains(&normalized) {
            Ok(normalized)
        } else {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                "virtual path not found",
            ))
        }
    }

    fn exists(&self, path: &Path) -> bool {
        normalize_virtual_path(path)
            .ok()
            .is_some_and(|normalized| self.files.contains_key(&normalized))
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let normalized = normalize_virtual_path(path)
            .map_err(|reason| io::Error::new(io::ErrorKind::InvalidInput, reason))?;
        self.files
            .get(&normalized)
            .map(|source| source.clone().into_bytes())
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "virtual file not found"))
    }
}

fn normalize_virtual_file_path(path: &Path) -> Result<PathBuf, CompilerError> {
    let normalized =
        normalize_virtual_path(path).map_err(|reason| invalid_virtual_path(path, reason))?;
    if normalized.as_os_str().is_empty() {
        return Err(invalid_virtual_path(path, "file path is empty"));
    }
    Ok(normalized)
}

fn normalize_virtual_path(path: &Path) -> Result<PathBuf, &'static str> {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::Normal(part) => normalized.push(part),
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if !normalized.pop() {
                    return Err("path escapes the virtual root");
                }
            }
            std::path::Component::RootDir | std::path::Component::Prefix(_) => {
                return Err("absolute paths are not allowed");
            }
        }
    }
    Ok(normalized)
}

fn invalid_virtual_path(path: &Path, reason: impl Into<String>) -> CompilerError {
    CompilerError::InvalidVirtualPath {
        path: path.to_path_buf(),
        reason: reason.into(),
    }
}

pub(crate) fn posix_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Join like upstream's `ConCatPathFileName`, which drops a leading `./`.
fn join_opened_path(directory: &str, name: &str) -> String {
    let separator = if directory.is_empty() || directory.ends_with('/') {
        ""
    } else {
        "/"
    };
    let path = format!("{directory}{separator}{}", name.replace('\\', "/"));
    match path.strip_prefix("./") {
        Some(rest) => rest.to_string(),
        None => path,
    }
}

/// Upstream's `ConCatPathFileName`: `name` is below `directory` also if it is an
/// absolute path, except below `.`.
fn join_include(directory: &Path, name: &str) -> PathBuf {
    let name = name.replace('\\', "/");
    if directory.as_os_str().is_empty() {
        return PathBuf::from(name);
    }
    let mut path = directory.as_os_str().to_os_string();
    path.push("/");
    path.push(name);
    match path.to_str().and_then(|path| path.strip_prefix("./")) {
        Some(rest) => PathBuf::from(rest),
        None => PathBuf::from(path),
    }
}

/// Where an included file is.
struct FoundInclude {
    path: PathBuf,
    canonical: PathBuf,
    /// The path as upstream has it.
    opened_path: String,
}

pub(crate) struct IncludeResolver<'a, F> {
    pub file_system: &'a F,
    /// The include path with an index. No more are asked for than needed.
    pub include_path: &'a dyn Fn(usize) -> Option<PathBuf>,
    /// Parsed files in dependency order (includes before includers).
    pub parsed_files: Vec<ParsedFile>,
    /// Canonical paths of files already parsed or being parsed. Files may
    /// include each other, so a file is entered here before its includes.
    pub seen: HashSet<PathBuf>,
    /// The parsed files by name and contents.
    pub contents: HashMap<(OsString, Vec<u8>), PathBuf>,
}

/// Maximum include depth to prevent stack overflow from deep include chains.
const MAX_INCLUDE_DEPTH: usize = 64;

/// Maximum number of included files to prevent OOM on malicious schemas (G3.20).
const MAX_INCLUDED_FILES: usize = 1000;

impl<F: SchemaFileSystem> IncludeResolver<'_, F> {
    pub fn resolve_file(
        &mut self,
        file_path: &Path,
        opened_path: &str,
        depth: usize,
    ) -> Result<PathBuf, CompilerError> {
        // G3.8: Prevent stack overflow from deep (non-circular) include chains
        if depth > MAX_INCLUDE_DEPTH {
            return Err(CompilerError::IncludeDepthLimit {
                depth,
                file: file_path.to_path_buf(),
            });
        }

        let canonical = self
            .file_system
            .canonicalize(file_path)
            .map_err(|_| CompilerError::FileNotFound(file_path.to_path_buf()))?;

        // Already parsed, or being parsed further up an include cycle -- skip.
        if !self.seen.insert(canonical.clone()) {
            return Ok(canonical);
        }

        // G3.20: Limit total number of included files before reading to prevent OOM
        if self.seen.len() > MAX_INCLUDED_FILES {
            return Err(CompilerError::IncludedFileLimit {
                count: self.seen.len(),
                limit: MAX_INCLUDED_FILES,
            });
        }

        // Read and parse.
        let source = self
            .file_system
            .read(&canonical)
            .map_err(|e| CompilerError::IoError {
                path: canonical.clone(),
                source: e,
            })?;

        let parser =
            FbsParser::from_bytes(&source).with_file_name(canonical.to_string_lossy().to_string());
        let output = parser.parse().map_err(|e| CompilerError::ParseError {
            file: canonical.clone(),
            message: e.to_string(),
        })?;

        // Like upstream, a file with the name and the contents of an earlier one
        // is that file, wherever it is.
        let name = canonical.file_name().unwrap_or_default().to_os_string();
        let hash = upstream_file_hash(opened_path, &source);
        let json = output.state.json_start.map(|start| {
            let (declarations, json) = source.split_at(start);
            let blank = |byte: &u8| if *byte == b'\n' { b'\n' } else { b' ' };
            declarations
                .iter()
                .map(blank)
                .chain(json.iter().copied())
                .collect()
        });
        match self.contents.entry((name, source)) {
            Entry::Occupied(earlier) => return Ok(earlier.get().clone()),
            Entry::Vacant(entry) => entry.insert(canonical.clone()),
        };

        // Recursively resolve includes.
        let mut include_order = Vec::new();
        let mut includes = Vec::new();
        for fbs_file in &output.schema.fbs_files {
            if let Some(include_name) = &fbs_file.filename {
                let found = self.find_include(include_name, file_path, opened_path)?;
                let dependency = self.resolve_file(&found.path, &found.opened_path, depth + 1)?;
                includes.push((
                    found.opened_path,
                    found.canonical.to_string_lossy().to_string(),
                    include_name.clone(),
                ));
                include_order.push((dependency, include_name.clone()));
            }
        }
        // In the order of the paths that find them, as upstream has them.
        includes.sort_by(|a, b| a.0.cmp(&b.0));
        includes.dedup_by(|a, b| a.0 == b.0);
        let includes = includes.into_iter().map(|(_, path, name)| (path, name));
        let includes = includes.collect();
        self.parsed_files.push(ParsedFile {
            includes,
            include_order,
            hash,
            json,
            path: canonical.clone(),
            schema: output.schema,
            state: output.state,
            opened_path: opened_path.to_string(),
        });

        Ok(canonical)
    }

    /// Look for an included file like upstream: in the directory of the
    /// including file, and then in the include paths.
    fn find_include(
        &self,
        name: &str,
        from_file: &Path,
        from_opened_path: &str,
    ) -> Result<FoundInclude, CompilerError> {
        // Upstream puts even an absolute path behind the directory, which
        // would be confusing where there are no absolute paths.
        if self.file_system.confines_includes() && Path::new(name).is_absolute() {
            return Err(CompilerError::AbsoluteIncludePath {
                include: name.to_string(),
                from: from_file.to_path_buf(),
            });
        }

        let directory = from_opened_path.rsplit_once('/').map_or("", |(dir, _)| dir);
        let own = from_file
            .parent()
            .map(|parent| (parent.to_path_buf(), directory.to_string()));
        let include_paths = (0..).map_while(self.include_path);
        let include_paths = include_paths.map(|path| {
            let opened = posix_path(&path);
            (path, opened)
        });
        for (directory, opened_directory) in own.into_iter().chain(include_paths) {
            let path = join_include(&directory, name);
            if self.file_system.exists(&path) {
                return Ok(FoundInclude {
                    canonical: self.canonical_include(name, &path, &directory, from_file)?,
                    path,
                    opened_path: join_opened_path(&opened_directory, name),
                });
            }
        }

        // A file that is only in memory.
        if let Some(path) = self.file_system.find_in_memory(name) {
            return Ok(FoundInclude {
                opened_path: posix_path(&path),
                canonical: path.clone(),
                path,
            });
        }

        Err(CompilerError::IncludeNotFound {
            include: name.to_string(),
            from: from_file.to_path_buf(),
        })
    }

    /// The canonical path of an include. If the file system confines includes,
    /// it must be below a search root, unlike `include "../../secret.fbs"`.
    fn canonical_include(
        &self,
        include_name: &str,
        resolved: &Path,
        search_root: &Path,
        from_file: &Path,
    ) -> Result<PathBuf, CompilerError> {
        let not_found = || CompilerError::IncludeNotFound {
            include: include_name.to_string(),
            from: from_file.to_path_buf(),
        };
        let canonical_resolved = self
            .file_system
            .canonicalize(resolved)
            .map_err(|_| not_found())?;
        if !self.file_system.confines_includes() {
            return Ok(canonical_resolved);
        }
        let canonical_root = self
            .file_system
            .canonicalize(search_root)
            .map_err(|_| not_found())?;

        if canonical_resolved.starts_with(&canonical_root) {
            return Ok(canonical_resolved);
        }
        let is_within_another_root = from_file
            .parent()
            .map(Path::to_path_buf)
            .into_iter()
            .chain((0..).map_while(self.include_path))
            .filter(|root| root != search_root)
            .filter_map(|root| self.file_system.canonicalize(&root).ok())
            .any(|root| canonical_resolved.starts_with(root));
        if is_within_another_root {
            return Ok(canonical_resolved);
        }

        Err(CompilerError::PathTraversal {
            include: include_name.to_string(),
            resolved: canonical_resolved,
            from: from_file.to_path_buf(),
        })
    }
}

// ---------------------------------------------------------------------------
// Schema merging
// ---------------------------------------------------------------------------

/// Collect the `native_include` statements like upstream's parser, which starts
/// a file again after each file that it includes for the first time. So the
/// statements before that `include` count again.
fn add_native_includes<'a>(
    file: &'a ParsedFile,
    by_path: &HashMap<&PathBuf, &'a ParsedFile>,
    seen: &mut HashSet<&'a PathBuf>,
    found: &mut Vec<String>,
) {
    seen.insert(&file.path);
    let statements = || {
        file.state
            .native_includes
            .iter()
            .zip(&file.state.includes_before_native)
    };
    for (position, (path, _)) in file.include_order.iter().enumerate() {
        let Some(included) = by_path.get(path).filter(|file| !seen.contains(&file.path)) else {
            continue;
        };
        let before = statements().filter(|(_, includes)| **includes <= position);
        found.extend(before.map(|(name, _)| name.clone()));
        add_native_includes(included, by_path, seen, found);
    }
    found.extend(statements().map(|(name, _)| name.clone()));
}

/// Collect the hash and the first `include` statement of every included file.
fn add_includes<'a>(
    file: &'a ParsedFile,
    by_path: &HashMap<&PathBuf, &'a ParsedFile>,
    seen: &mut HashSet<&'a PathBuf>,
    found: &mut BTreeMap<u64, String>,
) {
    seen.insert(&file.path);
    for (path, statement) in &file.include_order {
        let Some(included) = by_path.get(path).filter(|file| !seen.contains(&file.path)) else {
            continue;
        };
        found.insert(included.hash, statement.clone());
        add_includes(included, by_path, seen, found);
    }
}

/// Upstream `HashFile`: FNV-1a of the name of the file and of its contents up to
/// the first NUL.
fn upstream_file_hash(opened_path: &str, source: &[u8]) -> u64 {
    let fnv1a = |bytes: &[u8]| {
        bytes.iter().fold(0xcbf2_9ce4_8422_2645_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
        })
    };
    let name = opened_path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(opened_path);
    let text = source.split(|byte| *byte == 0).next().unwrap_or(source);
    match text {
        [] => fnv1a(name.as_bytes()),
        text => fnv1a(name.as_bytes()) ^ fnv1a(text),
    }
}

/// Merge schemas from multiple parsed files into a single `ParseOutput`. Each
/// file comes with whether it is an entry, and not included by another one.
pub(crate) fn merge_schemas<'a>(
    files: impl IntoIterator<Item = (&'a ParsedFile, bool)>,
) -> ParseOutput {
    let files: Vec<_> = files.into_iter().collect();
    let mut merged_schema = schema::Schema::default();
    let mut merged_state = ParserState::default();

    for (file, is_entry) in &files {
        let decl_file = file.path.to_string_lossy().to_string();
        let declarations = file.state.declarations.iter();
        merged_state
            .declarations
            .extend(declarations.map(|declaration| match declaration {
                Declaration::Object(index) => {
                    Declaration::Object(merged_schema.objects.len() + index)
                }
                Declaration::Enum(index) => Declaration::Enum(merged_schema.enums.len() + index),
                Declaration::Service(index) => {
                    Declaration::Service(merged_schema.services.len() + index)
                }
                Declaration::Attribute(_)
                | Declaration::RootType(_)
                | Declaration::EndOfInclude => declaration.clone(),
            }));

        for obj in &file.schema.objects {
            let mut obj = obj.clone();
            obj.declaration_file = Some(decl_file.clone());
            merged_schema.objects.push(obj);
        }

        for enum_decl in &file.schema.enums {
            let mut enum_decl = enum_decl.clone();
            enum_decl.declaration_file = Some(decl_file.clone());
            merged_schema.enums.push(enum_decl);
        }

        for service in &file.schema.services {
            let mut service = service.clone();
            service.declaration_file = Some(decl_file.clone());
            merged_schema.services.push(service);
        }

        merged_schema.fbs_files.push(schema::SchemaFile {
            filename: Some(decl_file),
            included_filenames: file.includes.iter().map(|i| i.0.clone()).collect(),
            include_statements: file.includes.iter().map(|i| i.1.clone()).collect(),
            native_includes: Vec::new(),
            opened_path: file.opened_path.clone(),
            last_namespace: file.state.last_namespace.clone(),
            namespaces: file.state.namespaces.clone(),
            all_includes: Vec::new(),
        });

        // The root type, file identifier and file extension belong to the
        // entry, and are not inherited from includes.
        if *is_entry {
            let (identifier, extension) = (&file.schema.file_ident, &file.schema.file_ext);
            merged_schema.file_ident = identifier.clone().or(merged_schema.file_ident);
            merged_schema.file_ext = extension.clone().or(merged_schema.file_ext);
        } else {
            merged_schema.file_ident = None;
            merged_schema.file_ext = None;
            merged_state.declarations.push(Declaration::EndOfInclude);
        }
    }
    if let (Some((entry, _)), Some(merged)) = (files.last(), merged_schema.fbs_files.last_mut()) {
        let by_path = files.iter().map(|(file, _)| (&file.path, *file)).collect();
        add_native_includes(
            entry,
            &by_path,
            &mut HashSet::new(),
            &mut merged.native_includes,
        );
        let mut includes = BTreeMap::new();
        add_includes(entry, &by_path, &mut HashSet::new(), &mut includes);
        merged.all_includes = includes.into_values().collect();
    }

    ParseOutput {
        schema: merged_schema,
        state: merged_state,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[cfg(unix)]
    fn create_file_symlink(target: &Path, link: &Path) -> bool {
        std::os::unix::fs::symlink(target, link).unwrap();
        true
    }

    #[cfg(windows)]
    fn create_file_symlink(target: &Path, link: &Path) -> bool {
        match std::os::windows::fs::symlink_file(target, link) {
            Ok(()) => true,
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => false,
            Err(error) => panic!("failed to create test symlink: {error}"),
        }
    }

    #[test]
    fn an_absolute_include_is_found_with_the_include_path_dot() {
        let dir = tempfile::tempdir().unwrap();
        let included = dir.path().join("sub/other.fbs");
        fs::create_dir(dir.path().join("sub")).unwrap();
        fs::write(&included, "table Other {}").unwrap();
        let source = format!(
            "include \"{}\";\ntable T {{ x:Other; }}",
            included.to_str().unwrap().replace('\\', "/")
        );
        let fbs_path = dir.path().join("test.fbs");
        fs::write(&fbs_path, &source).unwrap();

        let options = CompilerOptions {
            include_paths: vec![PathBuf::from(".")],
            ..CompilerOptions::default()
        };
        let schema = compile(&[fbs_path], &options).unwrap().schema;

        let names: Vec<_> = schema.objects.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(names, ["Other", "T"]);
    }

    #[test]
    fn an_include_can_leave_the_directory_of_its_file() {
        // Arrange
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("sub");
        fs::create_dir(&sub).unwrap();
        fs::write(dir.path().join("common.fbs"), "table Common { x:int; }").unwrap();
        let main = sub.join("main.fbs");
        fs::write(&main, "include \"../common.fbs\"; table T { c:Common; }").unwrap();

        // Act
        let result = compile(&[main], &CompilerOptions::default()).unwrap();

        // Assert
        let names = result.schema.objects.iter().map(|object| &object.name);
        assert_eq!(names.collect::<Vec<_>>(), ["Common", "T"]);
    }

    #[test]
    fn test_parent_include_within_explicit_search_root_allowed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        let schemas = root.join("schemas");
        fs::create_dir_all(&schemas).unwrap();
        fs::write(root.join("common.fbs"), "table Common { value:int; }").unwrap();

        let main = schemas.join("main.fbs");
        fs::write(
            &main,
            "include \"../common.fbs\";\ntable Main { common:Common; }\nroot_type Main;",
        )
        .unwrap();

        let options = CompilerOptions {
            include_paths: vec![root],
            ignore_root_type: false,
        };
        let result = compile(&[main], &options).unwrap();

        assert!(result
            .schema
            .objects
            .iter()
            .any(|object| object.name == "Common"));
    }

    #[test]
    fn test_relative_include_within_root_allowed() {
        // Create dir structure: root/sub/inner.fbs and root/main.fbs includes "sub/inner.fbs"
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("sub");
        fs::create_dir(&sub).unwrap();

        fs::write(sub.join("inner.fbs"), "table Inner { x:int; }").unwrap();
        let fbs_path = dir.path().join("main.fbs");
        fs::write(&fbs_path, "include \"sub/inner.fbs\";\ntable T { y:int; }").unwrap();

        let options = CompilerOptions::default();
        let result = compile(&[fbs_path], &options);
        assert!(
            result.is_ok(),
            "relative include should work: {:?}",
            result.err()
        );
    }

    #[test]
    fn entry_schema_metadata_overrides_included_schema_metadata() {
        // Arrange
        let files = [
            VirtualFile {
                path: PathBuf::from("included.fbs"),
                source: "namespace metadata; table Included { value:int; } root_type Included; file_identifier \"INCL\"; file_extension \"inc\";".to_string(),
            },
            VirtualFile {
                path: PathBuf::from("entry.fbs"),
                source: "include \"included.fbs\"; namespace metadata; table Entry { value:int; } root_type Entry; file_identifier \"ENTR\"; file_extension \"ent\";".to_string(),
            },
        ];

        // Act
        let result =
            compile_virtual(Path::new("entry.fbs"), &files, &CompilerOptions::default()).unwrap();

        // Assert
        assert_eq!(
            result
                .schema
                .root_table_index
                .map(|index| result.schema.objects[index].name.as_str()),
            Some("Entry")
        );
        assert_eq!(result.schema.file_ident.as_deref(), Some("ENTR"));
        assert_eq!(result.schema.file_ext.as_deref(), Some("ent"));
    }

    #[test]
    fn entry_schema_does_not_inherit_metadata_from_includes() {
        // Arrange
        let files = [
            VirtualFile {
                path: PathBuf::from("included.fbs"),
                source: "namespace metadata; table Included { value:int; } root_type Included; file_identifier \"INCL\"; file_extension \"inc\";".to_string(),
            },
            VirtualFile {
                path: PathBuf::from("entry.fbs"),
                source: "include \"included.fbs\"; namespace metadata; table Entry { value:int; }".to_string(),
            },
        ];

        // Act
        let result =
            compile_virtual(Path::new("entry.fbs"), &files, &CompilerOptions::default()).unwrap();

        // Assert
        assert_eq!(result.schema.root_table_index, None);
        assert_eq!(result.schema.file_ident, None);
        assert_eq!(result.schema.file_ext, None);
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn an_include_can_be_a_symlink_to_another_directory() {
        // Arrange
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        let outside = dir.path().join("outside");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("outside.fbs"), "table Outside { x:int; }").unwrap();
        if !create_file_symlink(Path::new("../outside/outside.fbs"), &root.join("link.fbs")) {
            return;
        }
        let main = root.join("main.fbs");
        fs::write(&main, "include \"link.fbs\"; table Main { o:Outside; }").unwrap();

        // Act
        let result = compile(&[main], &CompilerOptions::default()).unwrap();

        // Assert
        let names = result.schema.objects.iter().map(|object| &object.name);
        assert_eq!(names.collect::<Vec<_>>(), ["Outside", "Main"]);
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn test_symlink_include_inside_root_allowed() {
        let dir = tempfile::tempdir().unwrap();
        let types = dir.path().join("types");
        fs::create_dir(&types).unwrap();
        fs::write(types.join("inside.fbs"), "table Inside { value:int; }").unwrap();
        if !create_file_symlink(Path::new("types/inside.fbs"), &dir.path().join("link.fbs")) {
            return;
        }

        let main = dir.path().join("main.fbs");
        fs::write(
            &main,
            "include \"link.fbs\";\ntable Main { inside:Inside; }\nroot_type Main;",
        )
        .unwrap();

        let result = compile(&[main], &CompilerOptions::default()).unwrap();

        assert!(result
            .schema
            .objects
            .iter()
            .any(|object| object.name == "Inside"));
        assert!(result
            .schema
            .objects
            .iter()
            .any(|object| object.name == "Main"));
    }
}
