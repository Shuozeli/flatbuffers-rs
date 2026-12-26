//! Error messages for `Parser::error_` in the words of upstream, for programs
//! that look for them.

use flatc_rs_compiler::schema::Span;
use flatc_rs_compiler::{AnalyzeError, CompilerError};

pub fn compiler_message(error: &CompilerError) -> String {
    match error {
        // The path is a made-up one if the source has none.
        CompilerError::ParseError { message, .. } => message.clone(),
        CompilerError::AnalyzeError(error) => analyzer_message(error),
        CompilerError::IncludeNotFound { include, .. } => {
            format!("unable to locate include file: {include}")
        }
        error => error.to_string(),
    }
}

fn analyzer_message(error: &AnalyzeError) -> String {
    let (span, message) = match error {
        AnalyzeError::UnresolvedType {
            name,
            context,
            span,
        } if context.starts_with("root_type") => (span, format!("unknown root type: {name}")),
        AnalyzeError::UnresolvedType { name, span, .. } => (
            span,
            format!("type referenced but not defined (check namespace): {name}"),
        ),
        AnalyzeError::DuplicateName { name, span } => {
            (span, format!("datatype already exists: {name}"))
        }
        AnalyzeError::RootTypeMustBeTable { span, .. } => {
            (span, "root type must be a table".to_string())
        }
        AnalyzeError::DuplicateFieldName {
            field_name, span, ..
        } => (span, format!("field already exists: {field_name}")),
        AnalyzeError::DuplicateEnumValueName {
            value_name, span, ..
        } => (span, format!("enum value already exists: {value_name}")),
        AnalyzeError::DuplicateEnumValue { value, span, .. } => {
            (span, format!("all enum values must be unique: {value}"))
        }
        AnalyzeError::InvalidEnumUnderlyingType { span, .. } => {
            (span, "underlying enum type must be integral".to_string())
        }
        AnalyzeError::StructDefaultValue { span, .. } => (
            span,
            "default values are not supported for struct fields, table fields, or in structs."
                .to_string(),
        ),
        AnalyzeError::StructDeprecatedField { span, .. } => {
            (span, "can't deprecate fields in a struct".to_string())
        }
        AnalyzeError::EmptyStruct { name, span } => {
            (span, format!("size 0 structs not allowed: {name}"))
        }
        AnalyzeError::EnumValueOutOfRange {
            value,
            type_name,
            span,
            ..
        } => (
            span,
            format!("enum value does not fit: {value} is not a {type_name}"),
        ),
        AnalyzeError::EnumValueOverflow { last_value, .. } => (
            &None,
            format!("enum value does not fit, \"{last_value} + 1\""),
        ),
        AnalyzeError::BitFlagsValueOutOfRange { value, .. } => (
            &None,
            format!("bit flag out of range of underlying integral type: {value}"),
        ),
        AnalyzeError::DefaultValueOutOfRange {
            value,
            type_name,
            span,
            ..
        } => (
            span,
            format!("invalid number: \"{value}\", constant does not fit {type_name}"),
        ),
        AnalyzeError::UnknownEnumDefault {
            field, value, span, ..
        } => (
            span,
            format!("default value of `{value}` for field `{field}` is not part of enum"),
        ),
        AnalyzeError::ForceAlignNotPowerOf2 { value, span, .. } => (
            span,
            format!("force_align must be a power of two integer, got: {value}"),
        ),
        AnalyzeError::InvalidStructField {
            struct_name,
            field_name,
            reason,
            span,
        } => (
            span,
            format!("field `{struct_name}.{field_name}`: {reason}"),
        ),
        AnalyzeError::InvalidField {
            field,
            reason,
            span,
        } => (span, format!("field `{field}` {reason}")),
        AnalyzeError::InvalidUnionVariant {
            union_name,
            variant,
            reason,
            span,
        } => (span, format!("union `{union_name}`, `{variant}`: {reason}")),
        error => return error.to_string(),
    };
    match span {
        Some(Span { line, col, .. }) => format!("{line}: {col}: error: {message}"),
        None => format!("error: {message}"),
    }
}
