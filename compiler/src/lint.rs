//! Checks of a valid schema that are not part of the language: the warnings
//! of upstream's parser, and `--require-explicit-ids`.

use std::collections::HashSet;

use crate::schema::resolved::{ResolvedField, ResolvedObject, ResolvedSchema};
use crate::schema::{Attributes, BaseType, Schema};

/// What upstream warns about in `schema`.
pub fn schema_warnings(schema: &ResolvedSchema) -> Vec<String> {
    let mut warnings = Vec::new();
    for enum_def in &schema.enums {
        add_repeated(&mut warnings, enum_def.attributes.as_ref());
        for value in &enum_def.values {
            add_repeated(&mut warnings, value.attributes.as_ref());
        }
        let base_type = Some(enum_def.underlying_type.base_type);
        add_bit_flags(
            &mut warnings,
            &enum_def.name,
            enum_def.attributes.as_ref(),
            base_type,
        );
    }
    for object in &schema.objects {
        add_repeated(&mut warnings, object.attributes.as_ref());
        for field in &object.fields {
            if !is_companion(object, field) {
                add_name(&mut warnings, &object.name, &field.name);
                add_field(&mut warnings, field.attributes.as_ref());
            }
        }
    }
    for service in &schema.services {
        add_repeated(&mut warnings, service.attributes.as_ref());
        for call in &service.calls {
            add_repeated(&mut warnings, call.attributes.as_ref());
        }
    }
    warnings
}

/// What upstream warns about in declarations that may not be valid.
pub fn declaration_warnings(schema: &Schema) -> Vec<String> {
    let mut warnings = Vec::new();
    for enum_def in &schema.enums {
        let attributes = enum_def.attributes.as_ref();
        add_repeated(&mut warnings, attributes);
        for value in &enum_def.values {
            add_repeated(&mut warnings, value.attributes.as_ref());
        }
        let ty = enum_def.underlying_type.as_ref();
        let name = enum_def.name.as_deref().unwrap_or_default();
        add_bit_flags(
            &mut warnings,
            name,
            attributes,
            ty.and_then(|ty| ty.base_type),
        );
    }
    for object in &schema.objects {
        add_repeated(&mut warnings, object.attributes.as_ref());
        let object_name = object.name.as_deref().unwrap_or_default();
        for field in &object.fields {
            let name = field.name.as_deref().unwrap_or_default();
            add_name(&mut warnings, object_name, name);
            add_field(&mut warnings, field.attributes.as_ref());
        }
    }
    for service in &schema.services {
        add_repeated(&mut warnings, service.attributes.as_ref());
        for call in &service.calls {
            add_repeated(&mut warnings, call.attributes.as_ref());
        }
    }
    warnings
}

/// An attribute that is there twice. Only the first one counts.
fn add_repeated(warnings: &mut Vec<String>, attributes: Option<&Attributes>) {
    let mut seen = HashSet::new();
    let entries = attributes.into_iter().flat_map(|a| &a.entries);
    for name in entries.filter_map(|entry| entry.key.as_deref()) {
        if !seen.insert(name) {
            warnings.push(format!("attribute already found: {name}"));
        }
    }
}

fn add_field(warnings: &mut Vec<String>, attributes: Option<&Attributes>) {
    add_repeated(warnings, attributes);
    if attributes.is_some_and(|a| a.has("vector64") && a.has("offset64")) {
        let warning = "attribute `vector64` implies `offset64` and isn't required.";
        warnings.push(warning.to_string());
    }
}

fn add_name(warnings: &mut Vec<String>, object: &str, field: &str) {
    if !is_lower_snake_case(field) {
        warnings.push(format!(
            "{object}: field names should be lowercase snake_case, got: {field}"
        ));
    }
}

fn add_bit_flags(
    warnings: &mut Vec<String>,
    name: &str,
    attributes: Option<&Attributes>,
    base_type: Option<BaseType>,
) {
    let is_bit_flags = attributes.is_some_and(|attributes| attributes.has("bit_flags"));
    if is_bit_flags && !base_type.is_some_and(is_unsigned) {
        warnings.push(format!(
            "{name}: underlying type of bit_flags enum must be unsigned"
        ));
    }
}

/// The first field without an `id` attribute, as `Table.field`.
pub fn field_without_explicit_id(schema: &ResolvedSchema) -> Option<String> {
    let tables = schema.objects.iter().filter(|object| !object.is_struct);
    tables
        .flat_map(|object| object.fields.iter().map(move |field| (object, field)))
        .find(|(object, field)| {
            let has_id = field
                .attributes
                .as_ref()
                .is_some_and(|attributes| attributes.has("id"));
            !has_id && !is_companion(object, field)
        })
        .map(|(object, field)| format!("{}.{}", object.name, field.name))
}

/// Whether the field is the discriminator that the compiler adds for a union.
fn is_companion(object: &ResolvedObject, field: &ResolvedField) -> bool {
    let is_union = |field: &ResolvedField| {
        field.type_.base_type == BaseType::BASE_TYPE_UNION
            || field.type_.element_type == Some(BaseType::BASE_TYPE_UNION)
    };
    field.name.strip_suffix("_type").is_some_and(|name| {
        let mut fields = object.fields.iter();
        fields.any(|other| other.name == name && is_union(other))
    })
}

fn is_lower_snake_case(name: &str) -> bool {
    name.bytes()
        .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_'))
}

fn is_unsigned(base_type: BaseType) -> bool {
    matches!(
        base_type,
        BaseType::BASE_TYPE_U_TYPE
            | BaseType::BASE_TYPE_U_BYTE
            | BaseType::BASE_TYPE_U_SHORT
            | BaseType::BASE_TYPE_U_INT
            | BaseType::BASE_TYPE_U_LONG
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile_single;

    fn schema(source: &str) -> ResolvedSchema {
        compile_single(source).unwrap().schema
    }

    #[test]
    fn warns_about_declarations_in_front_of_an_error() {
        // Arrange
        let source = "table T { okName:int; } table {";
        let (output, error) = crate::parser::FbsParser::new(source).parse_until_error();

        // Act
        let warnings = declaration_warnings(&output.schema);

        // Assert
        assert!(error.is_some());
        assert_eq!(
            warnings,
            ["T: field names should be lowercase snake_case, got: okName"]
        );
    }

    #[test]
    fn warns_about_camel_case_fields_and_signed_bit_flags() {
        // Arrange
        let schema = schema("enum E:int (bit_flags) { A } table T { okName:int; ok:int; }");

        // Act
        let warnings = schema_warnings(&schema);

        // Assert
        assert_eq!(
            warnings,
            [
                "E: underlying type of bit_flags enum must be unsigned",
                "T: field names should be lowercase snake_case, got: okName",
            ]
        );
    }

    #[test]
    fn warns_about_attributes_without_an_effect() {
        // Arrange
        let schema =
            schema("table T (private, private) { a:[int] (vector64, offset64, id:0, id:1); }");

        // Act
        let warnings = schema_warnings(&schema);

        // Assert
        assert_eq!(
            warnings,
            [
                "attribute already found: private",
                "attribute already found: id",
                "attribute `vector64` implies `offset64` and isn't required.",
            ]
        );
    }

    #[test]
    fn a_union_with_an_id_gives_its_discriminator_an_id() {
        // Arrange
        let schema = schema("table A {} union U { A } table T { u:U (id:1); }");

        // Act
        let missing = field_without_explicit_id(&schema);

        // Assert
        assert_eq!(missing, None);
    }

    #[test]
    fn finds_the_first_field_without_an_id() {
        // Arrange
        let schema = schema("table T { a:int (id:0); } table V { b:int; }");

        // Act
        let missing = field_without_explicit_id(&schema);

        // Assert
        assert_eq!(missing.as_deref(), Some("V.b"));
    }
}
