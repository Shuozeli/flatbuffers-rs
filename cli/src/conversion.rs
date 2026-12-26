//! Conversions without a FlatBuffers schema (`--proto`, `--flexbuffers`), and
//! the options of JSON text. Follows upstream's `flatc.cpp` (Apache-2.0).

use std::fs;
use std::path::{Path, PathBuf};

use clap::{Args, ValueEnum};
use flatc_rs_compiler::flexbuffers::{json_to_flexbuffer, Reference, TextOptions};
use flatc_rs_compiler::json::{flexbuffer_fields, JsonTextOptions};
use flatc_rs_compiler::proto::{convert_proto, IdGapAction, ProtoOptions};
use flatc_rs_compiler::ResolvedSchema;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ProtoIdGap {
    Nop,
    Warn,
    Error,
}

#[derive(Args)]
pub struct ConversionArgs {
    /// Convert .proto files to .fbs files.
    #[arg(long)]
    pub proto: bool,

    /// Convert a oneof of a .proto file to a union.
    #[arg(long)]
    oneof_union: bool,

    /// Keep the field ids of a .proto file, without gaps, as id attributes.
    #[arg(long)]
    keep_proto_id: bool,

    /// What to do about gaps between the field ids of a .proto file.
    #[arg(long, value_enum, value_name = "ACTION", default_value = "warn")]
    proto_id_gap: ProtoIdGap,

    /// Add this namespace to the package of a .proto file.
    #[arg(long, value_name = "SUFFIX", default_value = "")]
    proto_namespace_suffix: String,

    /// Convert JSON files to FlexBuffers with -b, or FlexBuffers to JSON with
    /// -t. This needs no schema.
    #[arg(long)]
    pub flexbuffers: bool,

    /// Write strings in JSON as UTF-8, without \uXXXX escapes.
    #[arg(long)]
    natural_utf8: bool,

    /// Accept strings that are not UTF-8, and write such bytes to JSON as \xNN
    /// escapes, which are not standard JSON.
    #[arg(long)]
    pub allow_non_utf8: bool,

    /// Accept an array of bytes in JSON for a nested_flatbuffer field.
    #[arg(long)]
    pub json_nested_bytes: bool,
}

/// The options of [`super::Cli`] that the conversions use.
pub struct ConversionTask<'a> {
    pub files: Vec<&'a Path>,
    pub output_dir: &'a Path,
    pub file_names_only: bool,
    pub strict_json: bool,
}

impl ConversionArgs {
    /// Convert every `.proto` file. Returns the warnings.
    pub fn convert_protos(
        &self,
        task: &ConversionTask,
        include_paths: &[PathBuf],
        inline_imports: bool,
        keep_prefix: bool,
    ) -> Result<Vec<String>, String> {
        let options = ProtoOptions {
            include_paths: include_paths.to_vec(),
            inline_imports,
            keep_prefix,
            oneof_union: self.oneof_union,
            keep_ids: self.keep_proto_id,
            id_gaps: match self.proto_id_gap {
                ProtoIdGap::Nop => IdGapAction::Ignore,
                ProtoIdGap::Warn => IdGapAction::Warn,
                ProtoIdGap::Error => IdGapAction::Fail,
            },
            namespace_suffix: self.proto_namespace_suffix.clone(),
        };
        let mut warnings = Vec::new();
        for file in &task.files {
            let converted = convert_proto(file, &options).map_err(|error| error.to_string())?;
            warnings.extend(converted.warnings);
            task.write(file, "fbs", converted.schema.as_bytes())?;
        }
        Ok(warnings)
    }

    /// Convert every file from JSON, or to it.
    pub fn convert_flexbuffers(&self, task: &ConversionTask, to_json: bool) -> Result<(), String> {
        for file in &task.files {
            let content = fs::read(file)
                .map_err(|error| format!("failed to read {}: {error}", file.display()))?;
            let failed = |error| format!("{}: {error}", file.display());
            if to_json {
                let options = TextOptions {
                    quote_keys: task.strict_json,
                    ..TextOptions::default()
                };
                let text = Reference::root(&content)
                    .and_then(|root| root.to_text(&options))
                    .map_err(failed)?;
                task.write(file, "json", text.as_bytes())?;
            } else {
                let buffer = json_to_flexbuffer(&content, task.strict_json, self.allow_non_utf8)
                    .map_err(failed)?;
                task.write(file, "bin", &buffer)?;
            }
        }
        Ok(())
    }

    pub fn json_text_options(&self, strict: bool, schema: &ResolvedSchema) -> JsonTextOptions {
        JsonTextOptions {
            strict,
            natural_utf8: self.natural_utf8,
            allow_non_utf8: self.allow_non_utf8,
            flexbuffer_fields: flexbuffer_fields(schema),
        }
    }
}

impl ConversionTask<'_> {
    /// Write the result for `input` with another extension.
    fn write(&self, input: &Path, extension: &str, content: &[u8]) -> Result<(), String> {
        let stem = input
            .file_stem()
            .ok_or_else(|| format!("input path has no file name: {}", input.display()))?
            .to_string_lossy();
        let path = self.output_dir.join(format!("{stem}.{extension}"));
        if self.file_names_only {
            println!("{}", path.display());
            return Ok(());
        }
        fs::create_dir_all(self.output_dir)
            .and_then(|()| fs::write(&path, content))
            .map_err(|error| format!("failed to write {}: {error}", path.display()))
    }
}
