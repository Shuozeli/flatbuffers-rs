//! Converts `.proto` files to `.fbs`, like `flatc --proto`. A port of the proto
//! mode of upstream's `idl_parser.cpp` and of `idl_gen_fbs.cpp` (Apache-2.0).
//!
//! The conversion is best effort: services, options and extension ranges are
//! dropped, a `oneof` becomes a table or a union, and a map becomes a vector of
//! entries with a key.

mod model;
mod parser;
mod writer;

use std::path::{Path, PathBuf};

use flatc_rs_schema::BaseType;

/// What to do about unused numbers between the field ids of a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IdGapAction {
    Ignore,
    #[default]
    Warn,
    Fail,
}

#[derive(Debug, Clone, Default)]
pub struct ProtoOptions {
    /// Where to look for imports that are not next to the importing file.
    pub include_paths: Vec<PathBuf>,
    /// Write the types of imported files too, instead of `include` statements.
    pub inline_imports: bool,
    /// Keep the directories of imported files in `include` statements.
    pub keep_prefix: bool,
    /// Convert a `oneof` to a union instead of a table with all its fields.
    pub oneof_union: bool,
    /// Write `id` attributes, in the order of the proto field ids.
    pub keep_ids: bool,
    pub id_gaps: IdGapAction,
    /// Added after the package of every namespace, unless empty.
    pub namespace_suffix: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConvertedProto {
    /// The text of the `.fbs` file.
    pub schema: String,
    pub warnings: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ProtoError {
    #[error("cannot read {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{path}: the file is not UTF-8 text")]
    NotText { path: PathBuf },
    #[error("{path}: {message}")]
    Syntax { path: PathBuf, message: String },
    #[error("{0}")]
    FieldIds(String),
}

/// A `.proto` file with what it imports.
#[derive(Debug, Clone)]
pub struct ParsedProto(model::Declarations);

impl ParsedProto {
    /// Read a file and what it imports.
    pub fn read(path: &Path, options: &ProtoOptions) -> Result<Self, ProtoError> {
        parser::parse(path, options).map(Self)
    }

    /// Read `source`, which may be the content of the file `path`, and what it
    /// imports.
    pub fn parse(
        source: &[u8],
        path: Option<&Path>,
        options: &ProtoOptions,
    ) -> Result<Self, ProtoError> {
        let path = path.unwrap_or(Path::new(""));
        parser::parse_source(path, source.to_vec(), options).map(Self)
    }

    /// Write the schema `<stem>.fbs`. Only this checks the field ids.
    pub fn to_schema(
        &self,
        stem: &str,
        options: &ProtoOptions,
    ) -> Result<ConvertedProto, ProtoError> {
        writer::write(&mut self.0.clone(), stem, options)
    }
}

/// A message, or a table that stands for a `oneof` or map entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtoTable {
    pub name: String,
    /// With the package and the names of the enclosing messages.
    pub full_name: String,
    pub fields: Vec<ProtoField>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtoField {
    pub name: String,
    /// For a repeated field, the type of its elements.
    pub base_type: BaseType,
    pub is_repeated: bool,
    /// The index in [`ParsedProto::tables`].
    pub table: Option<usize>,
    /// The index in [`ParsedProto::enums`].
    pub enumeration: Option<usize>,
    pub is_required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtoEnum {
    pub name: String,
    /// With the package and the names of the enclosing messages.
    pub full_name: String,
    /// Whether it stands for a `oneof`.
    pub is_union: bool,
}

impl ParsedProto {
    /// The messages in the order of their declaration.
    pub fn tables(&self) -> Vec<ProtoTable> {
        let declarations = &self.0;
        let order = &declarations.table_order;
        let fields = |table: &model::Table| {
            let fields = table.fields.iter().map(|field| ProtoField {
                name: field.name.clone(),
                base_type: field.ty.base.into(),
                is_repeated: field.ty.is_vector,
                table: field
                    .ty
                    .table
                    .and_then(|id| order.iter().position(|other| *other == id)),
                enumeration: field.ty.enumeration,
                is_required: field.required,
            });
            fields.collect()
        };
        let tables = order.iter().map(|id| &declarations.tables[*id]);
        tables
            .map(|table| ProtoTable {
                name: table.name.clone(),
                full_name: declarations.namespaces[table.namespace].qualify(&table.name),
                fields: fields(table),
            })
            .collect()
    }

    /// The enums in the order of their declaration.
    pub fn enums(&self) -> Vec<ProtoEnum> {
        let enums = self.0.enums.iter();
        enums
            .map(|enumeration| ProtoEnum {
                name: enumeration.name.clone(),
                full_name: self.0.namespaces[enumeration.namespace].qualify(&enumeration.name),
                is_union: enumeration.is_union,
            })
            .collect()
    }
}

/// Convert a `.proto` file and what it imports.
pub fn convert_proto(path: &Path, options: &ProtoOptions) -> Result<ConvertedProto, ProtoError> {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    ParsedProto::read(path, options)?.to_schema(&stem, options)
}
