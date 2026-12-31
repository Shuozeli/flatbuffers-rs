mod conversion;
mod flatc_args;

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;

use clap::Parser;
use conversion::{ConversionArgs, ConversionTask};
use flatc_args::{FlatcArgs, SharedOptions};
use flatc_rs_compiler::schema::resolved::ResolvedSchema;
use flatc_rs_compiler::{
    bfbs::{serialize_schema_with_options, set_project_root, BfbsOptions},
    check_private_leak,
    codegen::{
        generate_flatc, generate_grpc, generate_java, generate_kotlin, generate_python,
        generate_rust, generate_rust_modules, generate_swift, runtime_language_warnings,
        service_warnings, swift_grpc_warnings, swift_option_warnings, CodeGenOptions,
        GeneratedFile, GrpcLanguage, IdlOptions, JavaCodeGenOptions, KotlinCodeGenOptions,
        Language, PythonCodeGenOptions, RuntimeLanguage, SwiftCodeGenOptions,
    },
    compile_inputs,
    conform::check_conform,
    json::{
        binary_to_json, format_json, read_typed_json, root_json_to_binary, EncoderOptions,
        JsonOptions, TypedJsonOptions,
    },
    lint::{field_without_explicit_id, schema_warnings},
    make_rule::make_rule,
    CompilerOptions,
};

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Parser)]
#[command(name = "flatc")]
#[command(about = "FlatBuffers schema compiler (Rust implementation)")]
#[command(version = VERSION)]
// Like the official compiler, accept a flag more than once.
#[command(args_override_self = true)]
struct Cli {
    /// Input .fbs files to compile, or .proto files with --proto. A .json file
    /// is data for the schema before it.
    files: Vec<PathBuf>,

    // -- General --
    /// Prefix PATH to all generated files.
    #[arg(short = 'o')]
    output_path: Option<PathBuf>,

    /// Search for includes in the specified path.
    #[arg(short = 'I')]
    include: Vec<PathBuf>,

    // -- Language selection (matching C++ flatc flags) --
    /// Generate Rust files for tables/structs.
    #[arg(short = 'r', long = "rust")]
    rust: bool,

    /// Generate TypeScript code for tables/structs.
    #[arg(short = 'T', long = "ts")]
    ts: bool,

    /// Generate TypeScript code for Node.js projects (alias for --ts).
    #[arg(long = "nodejs")]
    nodejs: bool,

    /// Generate Python dataclasses without a reader or builder (flatc-rs
    /// only).
    #[arg(long)]
    python_models: bool,

    /// Generate Swift code for tables/structs.
    #[arg(long)]
    swift: bool,

    /// Generate Java code for tables/structs.
    #[arg(short = 'j', long)]
    java: bool,

    /// Generate Kotlin code for tables/structs.
    #[arg(long)]
    kotlin: bool,

    #[command(flatten)]
    flatc: FlatcArgs,

    #[command(flatten)]
    conversion: ConversionArgs,

    // -- Codegen options --
    /// Generate an additional object-based API.
    #[arg(long)]
    gen_object_api: bool,

    /// Generate type name functions for C++ and Rust.
    #[arg(long)]
    gen_name_strings: bool,

    /// Generate not just code for the current schema files, but for all
    /// files it includes as well.
    #[arg(long)]
    gen_all: bool,

    // -- Rust-specific --
    /// Implement serde::Serialize on generated Rust types.
    #[arg(long)]
    rust_serialize: bool,

    /// Generate rust code in individual files with a module root file.
    #[arg(long)]
    rust_module_root_file: bool,

    /// Generate Rust readers over a pluggable byte-buffer abstraction.
    #[arg(long, conflicts_with = "rust_module_root_file")]
    rust_pluggable_buffer: bool,

    // -- File handling --
    /// The suffix appended to generated file names (default: '_generated').
    #[arg(long, default_value = "_generated")]
    filename_suffix: String,

    /// The extension appended to generated file names (overrides language default).
    #[arg(long)]
    filename_ext: Option<String>,

    /// Select or override the default root_type.
    #[arg(long)]
    root_type: Option<String>,

    /// When parsing schemas, require explicit ids (id: x).
    #[arg(long)]
    require_explicit_ids: bool,

    /// Print generated file names without writing to files.
    #[arg(long)]
    file_names_only: bool,

    /// Print a Makefile rule for the files of each generator instead of
    /// writing them.
    #[arg(short = 'M', conflicts_with = "file_names_only")]
    make_rules: bool,

    /// Inhibit all warning messages.
    #[arg(long)]
    no_warnings: bool,

    /// Treat all warnings as errors.
    #[arg(long)]
    warnings_as_errors: bool,

    /// Convert JSON files to FlatBuffers. With --schema, or without JSON
    /// files, serialize the schemas to .bfbs files.
    #[arg(short = 'b', long)]
    binary: bool,

    /// Serialize schemas to .bfbs files. With a language, this needs -b too.
    #[arg(long)]
    schema: bool,

    // -- JSON conversion (matching C++ flatc -t) --
    /// Convert FlatBuffer binary to JSON (provide data files after --).
    #[arg(short = 't', long = "json")]
    to_json: bool,

    /// Use strict JSON format.
    #[arg(long)]
    strict_json: bool,

    /// Output fields with default values in JSON.
    #[arg(long)]
    defaults_json: bool,

    /// When encoding JSON -> binary, emit fields even when they equal the default.
    #[arg(long)]
    force_defaults: bool,

    /// Allow unknown fields in JSON input instead of erroring.
    #[arg(long)]
    unknown_json: bool,

    /// Treat input binary as size-prefixed (4-byte length header).
    #[arg(long)]
    size_prefixed: bool,

    /// Allow binary input without checking the schema file identifier.
    #[arg(long)]
    raw_binary: bool,

    // -- Codegen control --
    /// Don't generate include statements for dependent schemas.
    #[arg(long)]
    no_includes: bool,

    /// Deprecated, include statements are the default.
    #[arg(long, hide = true)]
    gen_includes: bool,

    /// Generate pub(crate) for types with (private) attribute and validate
    /// that public types don't expose private types.
    #[arg(long)]
    no_leak_private_annotation: bool,

    /// Generate mutate methods for scalar fields (TypeScript, Swift, Java,
    /// Kotlin).
    #[arg(long)]
    gen_mutable: bool,

    /// Kotlin: generate the names of the values of every enum.
    #[arg(long)]
    reflect_names: bool,

    /// Deprecated alias of --gen-all.
    #[arg(long, hide = true)]
    ts_flat_files: bool,

    /// Deprecated alias of --gen-all.
    #[arg(long, hide = true)]
    ts_entry_points: bool,

    // -- BFBS options --
    /// Include doc comments in binary schema output.
    #[arg(long)]
    bfbs_comments: bool,

    /// Include the attributes that flatc itself knows in binary schema output.
    #[arg(long)]
    bfbs_builtins: bool,

    /// Set root path for relative filenames in BFBS output.
    #[arg(long)]
    bfbs_filenames: Option<PathBuf>,

    /// Use absolute paths in BFBS output (modifier for --bfbs-filenames).
    #[arg(long)]
    bfbs_absolute_paths: bool,

    // -- Schema evolution --
    /// Check backwards compatibility against a base schema file.
    #[arg(long)]
    conform: Option<PathBuf>,

    /// Search path for includes when compiling the --conform schema.
    #[arg(long)]
    conform_includes: Vec<PathBuf>,

    /// Data files (binary or JSON) for conversion. Specified after -- separator.
    #[arg(last = true)]
    data_files: Vec<PathBuf>,

    /// Annotate a FlatBuffers binary with schema information.
    /// Outputs an .afb file with hex dumps and field annotations.
    #[arg(long)]
    annotate: bool,

    /// Annotate only the first and the last element of every vector.
    #[arg(long, requires = "annotate")]
    annotate_sparse_vectors: bool,

    // -- flatc-rs extensions --
    /// Output the resolved schema as JSON (flatc-rs only).
    #[arg(long)]
    dump_schema: bool,
}

/// Compute the output file path for a given input .fbs file.
///
/// Follows C++ flatc convention: `{output_dir}/{stem}{suffix}.{ext}`
fn output_file_path(
    input: &Path,
    suffix: &str,
    ext: &str,
    output_dir: &Path,
) -> Result<PathBuf, String> {
    let stem = input
        .file_stem()
        .ok_or_else(|| format!("input path has no file name: {}", input.display()))?
        .to_string_lossy();
    let filename = format!("{stem}{suffix}.{ext}");
    Ok(output_dir.join(filename))
}

/// Write generated code to a file, creating parent directories as needed.
/// G3.13: Uses write-to-temp + rename for atomic output (no partial files on interrupt).
fn write_output(path: &Path, content: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create directory {}: {e}", parent.display()))?;
    }
    let tmp_path = path.with_extension("tmp");
    fs::write(&tmp_path, content)
        .map_err(|e| format!("failed to write {}: {e}", tmp_path.display()))?;
    fs::rename(&tmp_path, path).map_err(|e| {
        // Clean up temp file on rename failure
        let _ = fs::remove_file(&tmp_path);
        format!(
            "failed to rename {} -> {}: {e}",
            tmp_path.display(),
            path.display()
        )
    })
}

/// Find the table for `--root-type` like upstream: by its full name, or in the
/// last namespace of the schema.
fn find_root_type(name: &str, schema: &ResolvedSchema) -> Result<usize, String> {
    let file = schema.fbs_files.last();
    let namespace = file.and_then(|file| file.last_namespace.as_ref()?.namespace.as_deref());
    let nested = namespace.map(|namespace| format!("{namespace}.{name}"));
    let find = |name: &str| {
        let mut objects = schema.objects.iter();
        objects.position(|object| object.fully_qualified_name() == name)
    };
    let index = find(name).or_else(|| find(nested.as_deref()?));
    let index = index.ok_or_else(|| format!("unknown root type: {name}"))?;
    if schema.objects[index].is_struct {
        return Err("root type must be a table".to_string());
    }
    Ok(index)
}

fn selected_root_index(override_name: Option<&str>, schema: &ResolvedSchema) -> Option<usize> {
    match override_name {
        Some(name) => find_root_type(name, schema).ok(),
        None => schema.root_table_index,
    }
}

fn selected_root_type(override_name: Option<&str>, schema: &ResolvedSchema) -> Option<String> {
    let index = selected_root_index(override_name, schema)?;
    Some(schema.objects.get(index)?.fully_qualified_name())
}

fn required_root_type(cli: &Cli, schema: &ResolvedSchema) -> String {
    selected_root_type(cli.root_type.as_deref(), schema)
        .unwrap_or_else(|| exit_with_error(&"no root_type in schema and --root-type not specified"))
}

/// A JSON file among the schemas on the command line.
struct JsonInput {
    path: PathBuf,
    /// The position of the schema before it.
    schema_index: usize,
}

/// Remove the JSON files from `files`, which keeps the schemas.
fn take_json_inputs(files: &mut Vec<PathBuf>) -> Vec<JsonInput> {
    let mut schemas = Vec::new();
    let mut json_inputs = Vec::new();
    for path in files.drain(..) {
        let is_json = path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("json"));
        if !is_json {
            schemas.push(path);
        } else if let Some(schema_index) = schemas.len().checked_sub(1) {
            json_inputs.push(JsonInput { path, schema_index });
        } else {
            exit_with_error(&format!("{} has no schema before it", path.display()));
        }
    }
    *files = schemas;
    json_inputs
}

fn output_file(output_dir: &Path, input: &Path, extension: &str) -> PathBuf {
    let stem = input
        .file_stem()
        .map_or_else(|| "output".into(), |stem| stem.to_string_lossy());
    output_dir.join(format!("{stem}.{extension}"))
}

/// The file for the binary made from `input`, with the extension that the
/// schema asks for.
fn binary_output(output_dir: &Path, input: &Path, schema: &ResolvedSchema) -> PathBuf {
    let extension = schema.file_ext.as_deref().unwrap_or("bin");
    output_file(output_dir, input, extension)
}

fn encode_json_file(
    cli: &Cli,
    path: &Path,
    schema: &ResolvedSchema,
    options: &EncoderOptions,
) -> Vec<u8> {
    let name = path.display();
    let source = fs::read(path)
        .unwrap_or_else(|error| exit_with_error(&format!("failed to read {name}: {error}")));
    let root = selected_root_index(cli.root_type.as_deref(), schema);
    encode_json(cli, &source, schema, root, options)
        .unwrap_or_else(|error| exit_with_error(&format!("{name}: {error}")))
}

fn encode_json(
    cli: &Cli,
    source: &[u8],
    schema: &ResolvedSchema,
    root: Option<usize>,
    options: &EncoderOptions,
) -> Result<Vec<u8>, String> {
    let json_options = TypedJsonOptions {
        strict: cli.strict_json,
        skip_unknown: cli.unknown_json,
        nested_bytes: cli.conversion.json_nested_bytes,
        allow_non_utf8: cli.conversion.allow_non_utf8,
        ..TypedJsonOptions::default()
    };
    let json = read_typed_json(source, schema, root, &json_options)?;
    let root = root.ok_or("no root type set to parse json with")?;
    root_json_to_binary(&json.value, schema, root, options).map_err(|error| error.to_string())
}

fn codegen_file_filter(
    input_file: &Path,
    gen_all: bool,
) -> Result<Option<HashSet<String>>, String> {
    if gen_all {
        return Ok(None);
    }

    let path = fs::canonicalize(input_file)
        .map_err(|e| format!("failed to resolve input file {}: {e}", input_file.display()))?;
    Ok(Some(HashSet::from([path.to_string_lossy().to_string()])))
}

/// The schema for the Lua and Nim generators. Upstream runs them on a binary
/// schema, so their files name the declaring schema like `--schema` does.
fn schema_with_project_paths(cli: &Cli, index: usize, schema: &ResolvedSchema) -> ResolvedSchema {
    let mut schema = schema.clone();
    let root = project_root(cli, index);
    set_project_root(&mut schema, root.as_deref(), cli.bfbs_absolute_paths);
    schema
}

/// The directory that file names in a binary schema are relative to, for the
/// input number `index`. Without --bfbs-filenames it is, as in `flatc`, the
/// first directory of a schema that the command line names.
fn project_root(cli: &Cli, index: usize) -> Option<PathBuf> {
    let first_directory = || {
        let mut directories = cli.files[..=index].iter().filter_map(|file| file.parent());
        directories
            .find(|directory| !directory.as_os_str().is_empty())
            .map(Path::to_path_buf)
    };
    cli.bfbs_filenames
        .clone()
        .or_else(first_directory)
        .map(|root| fs::canonicalize(&root).unwrap_or(root))
}

/// Print a warning as the flags about warnings ask for.
fn warn(message: &str, cli: &Cli) {
    if cli.no_warnings {
        return;
    }
    eprintln!("warning: {message}");
    if cli.warnings_as_errors {
        exit_with_error(&"a warning was treated as an error");
    }
}

fn exit_with_error(error: &dyn std::fmt::Display) -> ! {
    eprintln!("error: {error}");
    process::exit(1);
}

/// Run a conversion that needs no FlatBuffers schema, if one was asked for.
fn convert_without_schema(cli: &Cli) -> bool {
    if !cli.conversion.proto && !cli.conversion.flexbuffers {
        return false;
    }
    let has_other_action =
        has_language(cli) || cli.dump_schema || cli.annotate || cli.conform.is_some();
    let files = cli.files.iter().chain(&cli.data_files);
    let task = ConversionTask {
        files: files.map(PathBuf::as_path).collect(),
        output_dir: cli.output_path.as_deref().unwrap_or(Path::new(".")),
        file_names_only: cli.file_names_only,
        strict_json: cli.strict_json,
    };
    if task.files.is_empty() {
        exit_with_error(&"missing input files");
    }
    if cli.make_rules {
        exit_with_error(&"-M is not supported with --proto and --flexbuffers");
    }
    if cli.conversion.proto {
        // Upstream also runs the other generators, but on tables without the
        // checks and offsets that a schema gets, so their code does not work.
        if has_other_action || cli.binary || cli.schema || cli.to_json || cli.conversion.flexbuffers
        {
            exit_with_error(&"--proto only writes .fbs files; compile these in a second step");
        }
        let inline_imports = cli.gen_all || cli.no_includes;
        let warnings = cli
            .conversion
            .convert_protos(&task, &cli.include, inline_imports, cli.flatc.keep_prefix)
            .unwrap_or_else(|error| exit_with_error(&error));
        for warning in warnings {
            warn(&warning, cli);
        }
        return true;
    }
    if has_other_action || (cli.binary || cli.schema) == cli.to_json {
        exit_with_error(
            &"--flexbuffers needs either --binary (-b) or --json (-t), and nothing else",
        );
    }
    if let Err(error) = cli.conversion.convert_flexbuffers(&task, cli.to_json) {
        exit_with_error(&error);
    }
    true
}

/// What happens to the files that the generators make.
enum Output {
    Write,
    /// Only print the names (`--file-names-only`).
    PrintNames,
    /// Collect the names for the next Makefile rule (`-M`).
    MakeRule(Vec<PathBuf>),
}

impl Output {
    fn emit(&mut self, path: &Path, content: impl AsRef<[u8]>) {
        match self {
            Self::Write => {
                write_output(path, content.as_ref()).unwrap_or_else(|e| exit_with_error(&e));
            }
            Self::PrintNames => println!("{}", path.display()),
            Self::MakeRule(targets) => targets.push(path.to_path_buf()),
        }
    }

    fn emit_all(&mut self, output_dir: &Path, files: &[GeneratedFile]) {
        for file in files {
            self.emit(&output_dir.join(&file.path), &file.code);
        }
    }

    /// Print the rule for the files since the last one.
    fn finish_rule(&mut self, sources: &[PathBuf]) {
        let Self::MakeRule(targets) = self else {
            return;
        };
        if !targets.is_empty() {
            let base = std::env::current_dir()
                .and_then(fs::canonicalize)
                .unwrap_or_default();
            println!("{}", make_rule(targets, sources, &base));
            targets.clear();
        }
    }
}

fn main() {
    let mut cli = Cli::parse();
    cli.root_type.take_if(|name| name.is_empty());

    if convert_without_schema(&cli) {
        return;
    }

    // -- Validation --
    if cli.annotate && cli.data_files.is_empty() && cli.files.len() > 1 {
        // `--annotate SCHEMA BINARY...`, without a separator.
        cli.data_files = cli.files.split_off(1);
    }
    let json_inputs = take_json_inputs(&mut cli.files);
    if cli.files.is_empty() {
        eprintln!("error: missing input files");
        process::exit(1);
    }

    let has_action = has_language(&cli)
        || cli.binary
        || cli.schema
        || cli.dump_schema
        || cli.to_json
        || cli.annotate
        || cli.conform.is_some();
    if !has_action {
        eprintln!(
            "error: no action specified, use a language such as --rust or --cpp, --json, --schema, --annotate, --conform, or --dump-schema"
        );
        process::exit(1);
    }

    if cli.gen_object_api && cli.kotlin {
        warn(
            "--gen-object-api has no effect on --kotlin, which has no Object API",
            &cli,
        );
    }

    // Validate --annotate requires data files
    if cli.annotate && cli.data_files.is_empty() {
        eprintln!("error: --annotate requires data files after -- separator");
        eprintln!("usage: flatc --annotate schema.fbs -- data.bin");
        process::exit(1);
    }

    // -b with data files: JSON -> binary
    let json_to_bin = (cli.binary || cli.schema)
        && !cli.data_files.is_empty()
        && cli.data_files.iter().all(|f| {
            f.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        });

    if cli.gen_includes {
        warn("--gen-includes is deprecated, it is the default", &cli);
    }
    for (selected, flag) in [
        (cli.ts_flat_files, "--ts-flat-files"),
        (cli.ts_entry_points, "--ts-entry-points"),
    ] {
        if selected {
            warn(&format!("{flag} is deprecated, use --gen-all"), &cli);
            cli.gen_all = true;
        }
    }

    // Warn about language-specific flags without the language.
    if cli.rust_serialize && !cli.rust {
        warn("--rust-serialize has no effect without --rust", &cli);
    }
    if cli.rust_module_root_file && !cli.rust {
        warn("--rust-module-root-file has no effect without --rust", &cli);
    }
    if cli.rust_pluggable_buffer && !cli.rust {
        warn("--rust-pluggable-buffer has no effect without --rust", &cli);
    }

    // -- Compile --
    let options = CompilerOptions {
        include_paths: cli.include.clone(),
        ignore_root_type: cli.root_type.is_some(),
    };

    let input_results = match compile_inputs(&cli.files, &options) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("error: {e}");
            process::exit(1);
        }
    };

    let schema = &input_results[0].schema;
    let enc_opts = EncoderOptions {
        unknown_json: cli.unknown_json,
        force_defaults: cli.force_defaults,
        json_nested_bytes: cli.conversion.json_nested_bytes,
        size_prefixed: cli.size_prefixed,
    };

    // Buffers made from the JSON after the declarations of a schema.
    let mut schema_data = Vec::new();
    for input_result in &input_results {
        if let Some(name) = cli.root_type.as_deref() {
            if let Err(error) = find_root_type(name, &input_result.schema) {
                exit_with_error(&error);
            }
        }
        for warning in schema_warnings(&input_result.schema) {
            warn(&warning, &cli);
        }
        if let Some(json) = &input_result.json {
            let schema = &input_result.schema;
            let path = &input_result.input_file;
            let root = schema.root_table_index;
            let buffer = encode_json(&cli, json, schema, root, &enc_opts)
                .unwrap_or_else(|error| exit_with_error(&format!("{}: {error}", path.display())));
            schema_data.push((path, schema, &input_result.source_files, buffer));
        }
        if cli.require_explicit_ids {
            if let Some(field) = field_without_explicit_id(&input_result.schema) {
                exit_with_error(&format!(
                    "field '{field}' has no 'id' attribute, which --require-explicit-ids needs"
                ));
            }
        }
    }

    // Validate JSON conversion: -t requires data files
    let has_json = !json_inputs.is_empty() || !schema_data.is_empty();
    if cli.to_json && cli.data_files.is_empty() && !has_json {
        eprintln!("error: --json (-t) requires data files after -- separator");
        eprintln!("usage: flatc -t schema.fbs -- data.bin");
        process::exit(1);
    }

    // -- Conform check --
    if let Some(ref conform_file) = cli.conform {
        let conform_opts = CompilerOptions {
            include_paths: if cli.conform_includes.is_empty() {
                cli.include.clone()
            } else {
                cli.conform_includes.clone()
            },
            ignore_root_type: false,
        };
        let base_result = match compile_inputs(std::slice::from_ref(conform_file), &conform_opts) {
            Ok(mut results) => results.remove(0),
            Err(e) => {
                eprintln!(
                    "error: failed to compile conform schema {}: {e}",
                    conform_file.display()
                );
                process::exit(1);
            }
        };
        for input_result in &input_results {
            if let Err(errors) = check_conform(&input_result.schema, &base_result.schema) {
                for err in &errors {
                    eprintln!("error in {}: {err}", input_result.input_file.display());
                }
                eprintln!("{} conformance error(s) found", errors.len());
                process::exit(1);
            }
        }
    }

    // -- Private leak check --
    if cli.no_leak_private_annotation {
        for input_result in &input_results {
            if let Err(e) = check_private_leak(&input_result.schema) {
                eprintln!("error in {}: {e}", input_result.input_file.display());
                process::exit(1);
            }
        }
    }

    // -- Output --
    let output_dir = cli.output_path.as_deref().unwrap_or(Path::new("."));
    let mut output = if cli.make_rules {
        Output::MakeRule(Vec::new())
    } else if cli.file_names_only {
        Output::PrintNames
    } else {
        Output::Write
    };

    if cli.dump_schema {
        // For dump_schema, serialize the legacy schema for backward compat
        let legacy_schema = match schema.as_legacy() {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error: failed to convert schema: {e}");
                process::exit(1);
            }
        };
        match serde_json::to_string_pretty(&legacy_schema) {
            Ok(json) => println!("{json}"),
            Err(e) => {
                eprintln!("error: failed to serialize schema: {e}");
                process::exit(1);
            }
        }
    }

    if writes_binary_schemas(&cli, has_json) {
        for (index, input_result) in input_results.iter().enumerate() {
            let bfbs = binary_schema(&cli, index, &input_result.schema);
            let input_file = &input_result.input_file;
            let stem = input_file
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "schema".to_string());
            let out_path = output_dir.join(format!("{stem}.bfbs"));
            output.emit(&out_path, &bfbs);
            output.finish_rule(&input_result.source_files);
        }
    }

    // -- JSON conversion --
    if cli.to_json || json_to_bin || has_json {
        let json_opts = JsonOptions {
            strict_json: cli.strict_json,
            output_defaults: cli.defaults_json,
            output_enum_identifiers: true,
            size_prefixed: cli.size_prefixed,
            raw_binary: cli.raw_binary,
            allow_non_utf8: cli.conversion.allow_non_utf8,
            verbatim_flexbuffers: true,
            ..JsonOptions::default()
        };

        let text_opts = cli.conversion.json_text_options(cli.strict_json, schema);

        // With --schema, a schema gives a binary schema instead of a `.bin`,
        // unless `-t` also asks for JSON output.
        let schema_data = schema_data
            .into_iter()
            .filter(|_| !cli.schema || cli.to_json)
            .map(|(path, schema, source_files, bin)| (path, schema, source_files, bin, true));
        let json_data = json_inputs.iter().map(|input| {
            let compiled = &input_results[input.schema_index];
            let buffer = encode_json_file(&cli, &input.path, &compiled.schema, &enc_opts);
            (
                &input.path,
                &compiled.schema,
                &compiled.source_files,
                buffer,
                false,
            )
        });
        for (path, schema, source_files, bin, is_schema_data) in schema_data.chain(json_data) {
            if (cli.binary || cli.schema) && !(is_schema_data && cli.schema) {
                output.emit(&binary_output(output_dir, path, schema), &bin);
            }
            if cli.to_json {
                let text_opts = cli.conversion.json_text_options(cli.strict_json, schema);
                let root_type_name = required_root_type(&cli, schema);
                let json_val = binary_to_json(&bin, schema, &root_type_name, &json_opts)
                    .unwrap_or_else(|error| exit_with_error(&error));
                let text = format_json(&json_val, &text_opts)
                    .unwrap_or_else(|error| exit_with_error(&error));
                output.emit(&output_file(output_dir, path, "json"), &text);
            }
            output.finish_rule(&with_data_file(source_files, path));
        }

        for data_file in &cli.data_files {
            if cli.to_json {
                // Binary -> JSON
                let buf = match fs::read(data_file) {
                    Ok(b) => b,
                    Err(e) => {
                        eprintln!("error: failed to read {}: {e}", data_file.display());
                        process::exit(1);
                    }
                };
                let root_type_name = required_root_type(&cli, schema);
                let json_val = match binary_to_json(&buf, schema, &root_type_name, &json_opts) {
                    Ok(v) => v,
                    Err(e) => {
                        eprintln!("error: failed to decode {}: {e}", data_file.display());
                        process::exit(1);
                    }
                };

                let json_str = format_json(&json_val, &text_opts).unwrap_or_else(|e| {
                    eprintln!("error: failed to serialize JSON: {e}");
                    process::exit(1);
                });

                output.emit(&output_file(output_dir, data_file, "json"), &json_str);
            } else if json_to_bin {
                let bin = encode_json_file(&cli, data_file, schema, &enc_opts);
                output.emit(&binary_output(output_dir, data_file, schema), &bin);
            }
            output.finish_rule(&with_data_file(&input_results[0].source_files, data_file));
        }
    }

    // -- Annotate --
    if cli.annotate {
        let root_type_name =
            selected_root_type(cli.root_type.as_deref(), schema).unwrap_or_else(|| {
                eprintln!("error: no root_type in schema and --root-type not specified");
                process::exit(1);
            });

        let schema_name = cli
            .files
            .first()
            .map_or_else(String::new, |path| path.display().to_string());
        let options = flatc_rs_compiler::annotator::AnnotateOptions {
            size_prefixed: cli.size_prefixed,
            sparse_vectors: cli.annotate_sparse_vectors,
        };

        for data_file in &cli.data_files {
            let buf = match fs::read(data_file) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("error: failed to read {}: {e}", data_file.display());
                    process::exit(1);
                }
            };

            let afb = match flatc_rs_compiler::annotator::annotate_binary(
                &buf,
                schema,
                &root_type_name,
                &schema_name,
                &data_file.display().to_string(),
                options,
            ) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("error: failed to annotate {}: {e}", data_file.display());
                    process::exit(1);
                }
            };

            let stem = data_file
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "output".to_string());
            let out_path = output_dir.join(format!("{stem}.afb"));

            output.emit(&out_path, &afb);
            output.finish_rule(&with_data_file(&input_results[0].source_files, data_file));
        }
    }

    let flatc_options = cli.flatc.options(&SharedOptions {
        gen_all: cli.gen_all,
        gen_mutable: cli.gen_mutable,
        gen_object_api: cli.gen_object_api,
        gen_name_strings: cli.gen_name_strings,
        reflect_names: cli.reflect_names,
        no_includes: cli.no_includes,
        no_leak_private_annotation: cli.no_leak_private_annotation,
        rust_serialize: cli.rust_serialize,
        rust_module_root_file: cli.rust_module_root_file,
        filename_suffix: &cli.filename_suffix,
        filename_ext: cli.filename_ext.as_deref(),
        bfbs_filenames: cli.bfbs_filenames.as_deref(),
    });

    // Options of each input; the Rust modules of all inputs share one root file.
    let mut rust_module_options = Vec::new();

    for (index, input_result) in input_results.iter().enumerate() {
        let input_file = &input_result.input_file;
        let schema = &input_result.schema;
        // Generate one output per direct input. Included declarations are added
        // to that output only when --gen-all is requested.
        let gen_only_files = codegen_file_filter(input_file, cli.gen_all).unwrap_or_else(|e| {
            eprintln!("error: {e}");
            process::exit(1);
        });

        let sources = &input_result.source_files;
        if cli.rust_pluggable_buffer && cli.rust {
            let rust_opts = CodeGenOptions {
                gen_name_constants: cli.gen_name_strings,
                gen_object_api: cli.gen_object_api,
                object_names: cli.flatc.object_names(),
                rust_serialize: cli.rust_serialize,
                gen_only_files: gen_only_files.clone(),
                no_includes: cli.no_includes,
                no_leak_private: cli.no_leak_private_annotation,
                rust_pluggable_buffer: true,
            };
            let ext = cli.filename_ext.as_deref().unwrap_or("rs");
            let code = generate_rust(schema, &rust_opts).unwrap_or_else(|e| exit_with_error(&e));
            let out_path = output_file_path(input_file, &cli.filename_suffix, ext, output_dir)
                .unwrap_or_else(|e| exit_with_error(&e));
            output.emit(&out_path, &code);
        }
        output.finish_rule(sources);

        if cli.python_models {
            let python_opts = PythonCodeGenOptions {
                gen_only_files: gen_only_files.clone(),
            };
            let ext = cli.filename_ext.as_deref().unwrap_or("py");
            let code = match generate_python(schema, &python_opts) {
                Ok(code) => code,
                Err(e) => {
                    eprintln!("error: {e}");
                    process::exit(1);
                }
            };
            let out_path = match output_file_path(input_file, &cli.filename_suffix, ext, output_dir)
            {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("error: {e}");
                    process::exit(1);
                }
            };

            output.emit(&out_path, &code);
        }
        output.finish_rule(sources);

        let file_stem = input_file
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        let options = IdlOptions {
            gen_only_files: gen_only_files.clone(),
            binary_schema: if flatc_options.binary_schema_gen_embed {
                binary_schema(&cli, index, schema)
            } else {
                Vec::new()
            },
            with_binary_schema_file: cli.schema,
            ..flatc_options.clone()
        };
        let mut languages = cli.flatc.languages();
        if cli.rust && cli.rust_module_root_file {
            rust_module_options.push(options.clone());
        } else if cli.rust && !cli.rust_pluggable_buffer {
            languages.push(Language::Rust);
        }
        if cli.ts || cli.nodejs {
            languages.push(Language::TypeScript);
        }
        for language in languages {
            let files = if matches!(language, Language::Lua | Language::Nim) {
                let schema = schema_with_project_paths(&cli, index, schema);
                let options = IdlOptions {
                    gen_only_files: None,
                    ..options.clone()
                };
                generate_flatc(&schema, language, &file_stem, &options)
            } else {
                generate_flatc(schema, language, &file_stem, &options)
            }
            .unwrap_or_else(|e| exit_with_error(&e));
            output.emit_all(output_dir, &files);
            output.finish_rule(sources);
        }

        for (selected, language, flag) in [
            (cli.swift, RuntimeLanguage::Swift, "--swift"),
            (cli.java, RuntimeLanguage::Java, "--java"),
            (cli.kotlin, RuntimeLanguage::Kotlin, "--kotlin"),
            (
                cli.flatc.languages().contains(&Language::KotlinKmp),
                RuntimeLanguage::KotlinMultiplatform,
                "--kotlin-kmp",
            ),
        ] {
            if selected {
                let mut warnings = runtime_language_warnings(schema, language, &gen_only_files);
                let has_grpc = matches!(language, RuntimeLanguage::Swift | RuntimeLanguage::Java);
                if !(cli.flatc.grpc && has_grpc) {
                    warnings.extend(service_warnings(schema, &gen_only_files));
                }
                for warning in warnings {
                    warn(&format!("{flag}: {warning}"), &cli);
                }
            }
        }

        if cli.swift {
            let swift_opts = SwiftCodeGenOptions {
                gen_only_files: gen_only_files.clone(),
                gen_mutable: cli.gen_mutable,
                // As upstream, --gen-all brings the imports back.
                no_includes: !options.include_dependence_headers && !cli.gen_all,
                gen_object_api: cli.gen_object_api,
                object_names: cli.flatc.object_names(),
                gen_json_emit: options.gen_json_coders,
                implementation_only: options.swift_implementation_only,
            };
            for warning in swift_option_warnings(schema, &swift_opts) {
                warn(&format!("--swift: {warning}"), &cli);
            }
            if cli.flatc.grpc {
                for warning in swift_grpc_warnings(schema, &gen_only_files) {
                    warn(&format!("--swift: {warning}"), &cli);
                }
            }
            let ext = cli.filename_ext.as_deref().unwrap_or("swift");
            let code = generate_swift(schema, &swift_opts).unwrap_or_else(|e| exit_with_error(&e));
            let out_path = output_file_path(input_file, &cli.filename_suffix, ext, output_dir)
                .unwrap_or_else(|e| exit_with_error(&e));
            output.emit(&out_path, &code);
        }
        output.finish_rule(sources);

        if cli.java {
            let java_opts = JavaCodeGenOptions {
                gen_only_files: gen_only_files.clone(),
                gen_mutable: cli.gen_mutable,
                gen_object_api: cli.gen_object_api,
                object_names: cli.flatc.object_names(),
                one_file: options.one_file.then(|| file_stem.clone()),
                filename_extension: cli.filename_ext.clone(),
                package_prefix: options.java_package_prefix.clone(),
                gen_nullable: options.gen_nullable,
                gen_generated: options.gen_generated,
                checkerframework: options.java_checkerframework,
                primitive_has_method: options.java_primitive_has_method,
            };
            let files = generate_java(schema, &java_opts).unwrap_or_else(|e| exit_with_error(&e));
            output.emit_all(output_dir, &files);
        }
        output.finish_rule(sources);

        if cli.kotlin {
            let kotlin_opts = KotlinCodeGenOptions {
                gen_only_files: gen_only_files.clone(),
                gen_mutable: cli.gen_mutable,
                reflect_names: cli.reflect_names,
                one_file: options.one_file.then(|| file_stem.clone()),
                filename_extension: cli.filename_ext.clone(),
                gen_jvmstatic: options.gen_jvmstatic,
            };
            let files =
                generate_kotlin(schema, &kotlin_opts).unwrap_or_else(|e| exit_with_error(&e));
            output.emit_all(output_dir, &files);
        }
        output.finish_rule(sources);

        // Last, since upstream's gRPC files replace classes of the same name.
        if cli.flatc.grpc {
            let mut grpc_languages = Vec::new();
            for language in cli.flatc.languages() {
                match FlatcArgs::grpc_language(language) {
                    Some(language) => grpc_languages.push(language),
                    None => warn(
                        &format!("there is no gRPC generator for {language:?}"),
                        &cli,
                    ),
                }
            }
            for (selected, language) in [
                (cli.java, GrpcLanguage::Java),
                (cli.swift, GrpcLanguage::Swift),
                (cli.ts || cli.nodejs, GrpcLanguage::TypeScript),
            ] {
                if selected {
                    grpc_languages.push(language);
                }
            }
            for (selected, name) in [(cli.rust, "Rust"), (cli.kotlin, "Kotlin")] {
                if selected {
                    warn(&format!("there is no gRPC generator for {name}"), &cli);
                }
            }
            for language in grpc_languages {
                let files = generate_grpc(schema, language, &file_stem, &options)
                    .unwrap_or_else(|e| exit_with_error(&e));
                output.emit_all(output_dir, &files);
                output.finish_rule(sources);
            }
        }
    }

    if !rust_module_options.is_empty() {
        let schemas: Vec<_> = input_results
            .iter()
            .map(|input_result| &input_result.schema)
            .zip(&rust_module_options)
            .collect();
        let files = generate_rust_modules(&schemas).unwrap_or_else(|e| exit_with_error(&e));
        output.emit_all(output_dir, &files);
        let sources: Vec<_> = input_results
            .iter()
            .flat_map(|input_result| input_result.source_files.iter().cloned())
            .collect();
        output.finish_rule(&sources);
    }
}

/// The files that a converted data file depends on.
fn with_data_file(sources: &[PathBuf], data_file: &Path) -> Vec<PathBuf> {
    let data_file = fs::canonicalize(data_file).unwrap_or_else(|_| data_file.to_path_buf());
    sources.iter().cloned().chain([data_file]).collect()
}

/// Whether to write `.bfbs` files. The official compiler does so only for `-b`
/// and `--schema` together; one of them is enough when it has no other use.
fn writes_binary_schemas(cli: &Cli, has_json_inputs: bool) -> bool {
    let has_data = has_json_inputs || !cli.data_files.is_empty();
    match (cli.binary, cli.schema) {
        (true, true) => true,
        (true, false) => !has_data,
        (false, true) => !has_data && !has_language(cli),
        (false, false) => false,
    }
}

fn has_language(cli: &Cli) -> bool {
    cli.rust
        || cli.ts
        || cli.nodejs
        || cli.python_models
        || !cli.flatc.languages().is_empty()
        || cli.swift
        || cli.java
        || cli.kotlin
}

/// The contents of the `.bfbs` file for the input number `index`.
fn binary_schema(cli: &Cli, index: usize, schema: &ResolvedSchema) -> Vec<u8> {
    let schema = schema_with_project_paths(cli, index, schema);
    let options = BfbsOptions {
        comments: cli.bfbs_comments,
        builtins: cli.bfbs_builtins,
    };
    serialize_schema_with_options(&schema, options).unwrap_or_else(|error| {
        eprintln!("error: failed to serialize schema: {error}");
        process::exit(1);
    })
}
