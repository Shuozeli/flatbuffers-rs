//! What is behind `flatbuffers::Parser`.

use std::borrow::Cow;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use flatc_rs_compiler::bfbs::{
    deserialize_resolved_schema, serialize_schema_with_options, BfbsOptions,
};
use flatc_rs_compiler::conform::check_conform;
use flatc_rs_compiler::json::{
    read_typed_json, root_json_to_binary, EncoderOptions, TypedJsonOptions,
};
use flatc_rs_compiler::lint::{declaration_warnings, field_without_explicit_id, schema_warnings};
use flatc_rs_compiler::parser::FbsParser;
use flatc_rs_compiler::proto::{ConvertedProto, IdGapAction, ParsedProto, ProtoOptions};
use flatc_rs_compiler::session::{json_start, SchemaSession};
use flatc_rs_compiler::{check_private_leak, CompilerError};
use flatc_rs_schema::resolved::ResolvedSchema;

use crate::ffi::Options;
use crate::languages;
use crate::messages::compiler_message;

#[derive(Default)]
pub struct Parser {
    session: SchemaSession,
    /// The declarations of all sources so far, or of a binary schema.
    schema: Option<ResolvedSchema>,
    is_binary_schema: bool,
    proto: Option<ParsedProto>,
    /// The warnings that the caller already has.
    reported: HashSet<String>,
}

/// One source for the parser.
pub struct Source<'a> {
    pub text: &'a [u8],
    pub path: Option<&'a Path>,
    pub include_path: &'a dyn Fn(usize) -> Option<PathBuf>,
}

#[derive(Default)]
pub struct Parsed {
    /// The buffer for the JSON of the source.
    pub buffer: Vec<u8>,
    /// How many bytes of the source were used.
    pub length: usize,
    /// The warnings and the error, one per line.
    pub messages: String,
    pub is_ok: bool,
}

impl Parsed {
    fn add_message(&mut self, message: &str) {
        if !self.messages.is_empty() {
            self.messages.push('\n');
        }
        self.messages.push_str(message);
    }
}

impl Parser {
    /// `Parser::Parse`: declarations, a JSON object, or both.
    pub fn parse(&mut self, source: &Source, options: &Options) -> Parsed {
        let mut parsed = Parsed::default();
        let result = if options.proto_mode {
            self.parse_proto(source, options)
        } else {
            self.parse_source(source, options, &mut parsed)
        };
        match result {
            Ok(length) => {
                parsed.length = length;
                parsed.is_ok = true;
            }
            Err(message) => parsed.add_message(&message),
        }
        parsed
    }

    fn parse_proto(&mut self, source: &Source, options: &Options) -> Result<usize, String> {
        let options = proto_options(options, source.include_path);
        let proto = ParsedProto::parse(source.text, source.path, &options);
        self.proto = Some(proto.map_err(|error| error.to_string())?);
        Ok(source.text.len())
    }

    fn parse_source(
        &mut self,
        source: &Source,
        options: &Options,
        parsed: &mut Parsed,
    ) -> Result<usize, String> {
        let start = json_start(source.text)?;
        // Without white space at the end, so that this can be empty.
        let declarations = source.text[..start.unwrap_or(source.text.len())].trim_ascii_end();
        if has_declarations(declarations) {
            self.add_declarations(declarations, source, options, parsed)?;
        }
        match start {
            Some(start) => self.read_json(source.text, start, options, parsed),
            None => Ok(source.text.len()),
        }
    }

    fn add_declarations(
        &mut self,
        text: &[u8],
        source: &Source,
        options: &Options,
        parsed: &mut Parsed,
    ) -> Result<(), String> {
        if self.is_binary_schema {
            return Err("cannot add declarations to a schema from a binary file".to_string());
        }
        let text = std::str::from_utf8(text).map_err(|_| "illegal UTF-8 sequence")?;
        let result = self.session.add(text, source.path, source.include_path);
        let warnings = match &result {
            Ok(schema) => schema_warnings(schema),
            // Upstream reads and checks at once, so it warns about what is in
            // front of the error.
            Err(_) => declaration_warnings(&FbsParser::new(text).parse_until_error().0.schema),
        };
        let mut has_warnings = false;
        for warning in warnings {
            if !options.no_warnings && self.reported.insert(warning.clone()) {
                parsed.add_message(&format!("warning: {warning}"));
                has_warnings = true;
            }
        }
        let schema = result.map_err(|error| compiler_message(&error))?;
        if has_warnings && options.warnings_as_errors {
            return Err("treating warnings as errors, failed due to above warnings".to_string());
        }
        languages::check(&schema, options.lang_to_generate)?;
        if options.no_leak_private_annotations {
            check_private_leak(&schema)
                .map_err(|error| compiler_message(&CompilerError::AnalyzeError(error)))?;
        }
        if options.require_explicit_ids {
            if let Some(field) = field_without_explicit_id(&schema) {
                return Err(format!(
                    "all fields must have an 'id' attribute when --require-explicit-ids is used: \
                     {field}"
                ));
            }
        }
        self.schema = Some(schema);
        Ok(())
    }

    /// `Parser::ParseJson`: only a JSON object.
    pub fn parse_json(&self, text: &[u8], options: &Options) -> Parsed {
        let mut parsed = Parsed::default();
        match self.read_json(text, 0, options, &mut parsed) {
            Ok(length) => {
                parsed.length = length;
                parsed.is_ok = true;
            }
            Err(message) => parsed.add_message(&message),
        }
        parsed
    }

    /// Read the object at `start`, and return where it ends.
    fn read_json(
        &self,
        source: &[u8],
        start: usize,
        options: &Options,
        parsed: &mut Parsed,
    ) -> Result<usize, String> {
        // Blank out the declarations, which keeps the line numbers.
        let blank = |byte: &u8| if *byte == b'\n' { b'\n' } else { b' ' };
        let text = if start == 0 {
            Cow::Borrowed(source)
        } else {
            let declarations = source[..start].iter().map(blank);
            declarations
                .chain(source[start..].iter().copied())
                .collect()
        };

        let empty = ResolvedSchema::default();
        let schema = self.schema.as_ref().unwrap_or(&empty);
        let json_options = TypedJsonOptions {
            strict: options.strict_json,
            protobuf_ascii: options.protobuf_ascii_alike,
            skip_unknown: options.skip_unexpected_fields_in_json,
            nested_bytes: options.json_nested_legacy_flatbuffers,
            allow_non_utf8: options.allow_non_utf8,
            ignore_trailing_text: !options.require_json_eof,
        };
        let root = schema.root_table_index;
        let json = read_typed_json(&text, schema, root, &json_options)?;
        let encoder_options = EncoderOptions {
            force_defaults: options.force_defaults,
            json_nested_bytes: options.json_nested_legacy_flatbuffers,
            size_prefixed: options.size_prefixed,
            ..EncoderOptions::default()
        };
        // Without a root there is an error above.
        let root = root.unwrap_or_default();
        parsed.buffer = root_json_to_binary(&json.value, schema, root, &encoder_options)
            .map_err(|error| error.to_string())?;
        Ok(json.length)
    }

    /// `Parser::Deserialize`: use a binary schema.
    pub fn deserialize(&mut self, buffer: &[u8]) -> Result<(), String> {
        let schema = deserialize_resolved_schema(buffer).map_err(|error| error.to_string())?;
        *self = Self {
            schema: Some(schema),
            is_binary_schema: true,
            ..Self::default()
        };
        Ok(())
    }

    /// `Parser::Serialize`: the binary schema.
    pub fn serialize(&self, options: &Options) -> Result<Vec<u8>, String> {
        let empty = ResolvedSchema::default();
        let schema = self.schema.as_ref().unwrap_or(&empty);
        let options = BfbsOptions {
            comments: options.binary_schema_comments,
            builtins: options.binary_schema_builtins,
        };
        serialize_schema_with_options(schema, options).map_err(|error| error.to_string())
    }

    /// `Parser::ConformTo`: the first violation, or nothing.
    pub fn conform_to(&self, base: &Self) -> String {
        let (Some(schema), Some(base)) = (&self.schema, &base.schema) else {
            return String::new();
        };
        let errors = check_conform(schema, base).err().unwrap_or_default();
        errors
            .into_iter()
            .next()
            .map_or_else(String::new, |error| error.message)
    }

    pub fn schema(&self) -> Option<&ResolvedSchema> {
        self.schema.as_ref()
    }

    pub fn proto(&self) -> Option<&ParsedProto> {
        self.proto.as_ref()
    }

    /// The schema for what the parser read in proto mode.
    pub fn proto_schema(&self, stem: &str, options: &Options) -> Result<ConvertedProto, String> {
        let proto = self
            .proto
            .as_ref()
            .ok_or("only what was read in proto mode can be written as a schema")?;
        proto
            .to_schema(stem, &proto_options(options, &|_| None))
            .map_err(|error| error.to_string())
    }
}

/// Whether there is anything but comments.
fn has_declarations(text: &[u8]) -> bool {
    let mut rest = text;
    loop {
        rest = rest.trim_ascii_start();
        let end = if rest.starts_with(b"//") {
            rest.iter().position(|byte| b"\r\n".contains(byte))
        } else if rest.starts_with(b"/*") {
            rest.windows(2)
                .skip(2)
                .position(|pair| pair == b"*/")
                .map(|end| end + 4)
        } else {
            return !rest.is_empty();
        };
        rest = end.map_or(&[], |end| &rest[end..]);
    }
}

fn proto_options(
    options: &Options,
    include_path: &dyn Fn(usize) -> Option<PathBuf>,
) -> ProtoOptions {
    // SAFETY: the options are only used during the call that they are for.
    let suffix = unsafe { options.proto_namespace_suffix.get() };
    ProtoOptions {
        include_paths: (0..).map_while(include_path).collect(),
        inline_imports: !options.include_dependence_headers,
        keep_prefix: options.keep_prefix,
        oneof_union: options.proto_oneof_union,
        keep_ids: options.keep_proto_id,
        id_gaps: match options.proto_id_gap_action {
            0 => IdGapAction::Ignore,
            1 => IdGapAction::Warn,
            _ => IdGapAction::Fail,
        },
        namespace_suffix: String::from_utf8_lossy(suffix).into_owned(),
    }
}
