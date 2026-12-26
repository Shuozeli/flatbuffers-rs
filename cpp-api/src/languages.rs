//! Which languages support the features that not all of them have. Tables of
//! upstream's `idl_parser.cpp` (Apache-2.0).

use flatc_rs_compiler::schema::resolved::ResolvedSchema;
use flatc_rs_compiler::schema::BaseType;

/// The bits of `IDLOptions::Language`.
const JAVA: u64 = 1 << 0;
const CSHARP: u64 = 1 << 1;
const GO: u64 = 1 << 2;
const CPP: u64 = 1 << 3;
const PYTHON: u64 = 1 << 5;
const PHP: u64 = 1 << 6;
const JSON: u64 = 1 << 7;
const BINARY: u64 = 1 << 8;
const TS: u64 = 1 << 9;
const JSON_SCHEMA: u64 = 1 << 10;
const LOBSTER: u64 = 1 << 13;
const RUST: u64 = 1 << 14;
const KOTLIN: u64 = 1 << 15;
const SWIFT: u64 = 1 << 16;
const NIM: u64 = 1 << 17;
const KOTLIN_KMP: u64 = 1 << 19;
/// `IDLOptions::kMAX`.
const MAX: u64 = KOTLIN_KMP + 1;

const OPTIONAL_SCALARS: u64 = RUST
    | SWIFT
    | LOBSTER
    | KOTLIN
    | KOTLIN_KMP
    | CPP
    | JAVA
    | CSHARP
    | TS
    | BINARY
    | GO
    | PYTHON
    | JSON
    | NIM;
const DEFAULT_VECTORS_AND_STRINGS: u64 = RUST | SWIFT | NIM | CPP | BINARY | JSON | TS;
const ADVANCED_UNIONS: u64 =
    CPP | TS | PHP | JAVA | CSHARP | KOTLIN | BINARY | SWIFT | NIM | JSON | KOTLIN_KMP;
const ARRAYS: u64 = CPP | PYTHON | JAVA | CSHARP | JSON_SCHEMA | JSON | BINARY | RUST | TS | SWIFT;
const OFFSETS_64: u64 = CPP | JSON | BINARY;
const UNION_UNDERLYING_TYPES: u64 = CPP | TS | BINARY;

/// `Parser::SupportsOptionalScalars`. Without a language the answer is no.
pub fn support_optional_scalars(languages: u64) -> bool {
    languages > 0 && languages < MAX && languages & !OPTIONAL_SCALARS == 0
}

/// Reject what one of the languages does not support. Members of a union that
/// are not tables need at least one language that supports them.
pub fn check(schema: &ResolvedSchema, languages: u64) -> Result<(), String> {
    let some_lacks = |supported: u64| languages & !supported != 0;
    for field in schema.objects.iter().flat_map(|object| &object.fields) {
        let ty = &field.type_;
        let is_vector = matches!(
            ty.base_type,
            BaseType::BASE_TYPE_VECTOR | BaseType::BASE_TYPE_VECTOR64
        );
        let has_default = field.default_string.is_some();
        let problem = if ty.base_type == BaseType::BASE_TYPE_ARRAY && some_lacks(ARRAYS) {
            "Arrays are not yet supported in all the specified programming languages."
        } else if is_vector
            && ty.element_type == Some(BaseType::BASE_TYPE_UNION)
            && some_lacks(ADVANCED_UNIONS)
        {
            "Vectors of unions are not yet supported in at least one of the specified \
             programming languages."
        } else if (is_vector || ty.base_type == BaseType::BASE_TYPE_STRING)
            && has_default
            && some_lacks(DEFAULT_VECTORS_AND_STRINGS)
        {
            "Default values for strings and vectors are not supported in one of the specified \
             programming languages"
        } else if ty.base_type.is_scalar()
            && field.is_optional
            && languages != 0
            && !support_optional_scalars(languages)
        {
            "Optional scalars are not yet supported in at least one of the specified programming \
             languages."
        } else if field.is_offset_64 && some_lacks(OFFSETS_64) {
            "64-bit offsets are not yet supported in at least one of the specified programming \
             languages."
        } else {
            continue;
        };
        return Err(format!("{problem} (field {})", field.name));
    }
    for union_def in schema.enums.iter().filter(|enum_def| enum_def.is_union) {
        if union_def.underlying_type.base_type != BaseType::BASE_TYPE_U_TYPE
            && some_lacks(UNION_UNDERLYING_TYPES)
        {
            return Err(
                "Underlying type for union is not yet supported in at least one of the \
                        specified programming languages."
                    .to_string(),
            );
        }
        if languages != 0 && !some_lacks(ADVANCED_UNIONS) {
            continue;
        }
        let mut variants = union_def.values.iter();
        let other = variants.find(|variant| {
            variant.union_type.is_some_and(|ty| {
                matches!(
                    ty.base_type,
                    BaseType::BASE_TYPE_STRUCT | BaseType::BASE_TYPE_STRING
                )
            })
        });
        if let Some(variant) = other {
            return Err(format!(
                "only tables can be union elements in the generated language: {}",
                variant.name
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{check, support_optional_scalars, CPP, GO, JAVA, MAX, PHP};
    use flatc_rs_compiler::compile_single;

    #[test]
    fn optional_scalars_need_known_languages() {
        // Arrange
        let languages = [0, CPP, CPP | JAVA, CPP | PHP, MAX];

        // Act
        let supported = languages.map(support_optional_scalars);

        // Assert
        assert_eq!(supported, [false, true, true, false, false]);
    }

    #[test]
    fn a_struct_in_a_union_needs_a_language_that_has_it() {
        // Arrange
        let source = "struct S { x:int; } union U { S } table T { u:U; }";
        let schema = compile_single(source).unwrap().schema;

        // Act
        let results = [0, CPP, GO].map(|languages| check(&schema, languages).is_ok());

        // Assert
        assert_eq!(results, [false, true, false]);
    }
}
