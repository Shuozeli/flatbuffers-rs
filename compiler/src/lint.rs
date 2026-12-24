//! Checks of a valid schema that are not part of the language: the warnings
//! of upstream's parser, and `--require-explicit-ids`.

use flatc_rs_schema::resolved::{ResolvedField, ResolvedObject, ResolvedSchema};
use flatc_rs_schema::{BaseType, Schema};

/// What upstream warns about in `schema`.
pub fn schema_warnings(schema: &ResolvedSchema) -> Vec<String> {
    let mut warnings = Vec::new();
    for enum_def in &schema.enums {
        let is_bit_flags = enum_def
            .attributes
            .as_ref()
            .is_some_and(|attributes| attributes.has("bit_flags"));
        if is_bit_flags && !is_unsigned(enum_def.underlying_type.base_type) {
            warnings.push(signed_bit_flags(&enum_def.name));
        }
    }
    for object in &schema.objects {
        for field in &object.fields {
            if !is_companion(object, field) && !is_lower_snake_case(&field.name) {
                warnings.push(name_style(&object.name, &field.name));
            }
        }
    }
    warnings
}

/// What upstream warns about in declarations that may not be valid.
pub fn declaration_warnings(schema: &Schema) -> Vec<String> {
    let mut warnings = Vec::new();
    for enum_def in &schema.enums {
        let attributes = enum_def.attributes.as_ref();
        let is_bit_flags = attributes.is_some_and(|attributes| attributes.has("bit_flags"));
        let base_type = enum_def
            .underlying_type
            .as_ref()
            .and_then(|ty| ty.base_type);
        if is_bit_flags && !base_type.is_some_and(is_unsigned) {
            warnings.push(signed_bit_flags(enum_def.name.as_deref().unwrap_or("")));
        }
    }
    for object in &schema.objects {
        let names = object
            .fields
            .iter()
            .filter_map(|field| field.name.as_deref());
        for name in names.filter(|name| !is_lower_snake_case(name)) {
            warnings.push(name_style(object.name.as_deref().unwrap_or(""), name));
        }
    }
    warnings
}

fn signed_bit_flags(name: &str) -> String {
    format!("{name}: underlying type of bit_flags enum must be unsigned")
}

fn name_style(object: &str, field: &str) -> String {
    format!("{object}: field names should be lowercase snake_case, got: {field}")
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
    !name.bytes().any(|byte| byte.is_ascii_uppercase())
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
        let (output, error) = flatc_rs_parser::FbsParser::new(source).parse_until_error();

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
