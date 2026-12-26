//! The schema as upstream's BFBS based generators (Lua and Nim) see it, after
//! `Parser::Serialize` of `idl_parser.cpp` and with the helpers of `bfbs_gen.h`
//! (Apache-2.0).
//!
//! A serialized schema has the types in the order of their qualified names and
//! also those of included files, whose code is always generated.

use super::base::parse_float;
use super::model::{Definition, EnumDef, FieldDef, Idl, StructDef, Type};

pub(super) fn sorted_enums<'a>(idl: &'a Idl<'_>) -> Vec<&'a EnumDef> {
    let mut enums: Vec<_> = idl.enums.iter().collect();
    enums.sort_by_key(|def| def.def.fully_qualified_name());
    enums
}

pub(super) fn sorted_structs<'a>(idl: &'a Idl<'_>) -> Vec<&'a StructDef> {
    let mut structs: Vec<_> = idl.structs.iter().collect();
    structs.sort_by_key(|def| def.def.fully_qualified_name());
    structs
}

/// `reflection.Type.element_size`.
pub(super) fn element_size(idl: &Idl<'_>, ty: &Type) -> usize {
    match idl.type_struct(ty) {
        // Tables have no size.
        Some(def) if ty.is_vector() && def.bytesize != 0 => def.bytesize,
        _ => ty.element.size_of(),
    }
}

/// `reflection.Field.default_integer`: 0 for `null` and for a `ulong` that
/// does not fit.
pub(super) fn default_integer(field: &FieldDef) -> i64 {
    field.constant.parse().unwrap_or(0)
}

/// `reflection.Field.default_real`: 0 for `null`.
pub(super) fn default_real(field: &FieldDef) -> f64 {
    parse_float(&field.constant).unwrap_or(0.0)
}

/// Upstream `NumToString<double>`: up to 12 decimals and no exponent.
pub(super) fn double_text(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_string();
    }
    if value.is_infinite() {
        return value.to_string();
    }
    let text = format!("{value:.12}");
    let text = text.trim_end_matches('0');
    // Keep one digit after the point.
    if text.ends_with('.') {
        format!("{text}0")
    } else {
        text.to_string()
    }
}

/// `prefix.name`, or only `name` without a prefix.
pub(super) fn qualified(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_string()
    } else {
        format!("{prefix}.{name}")
    }
}

/// The lines of the banner that name the origin of a type.
pub(super) fn origin(idl: &Idl<'_>, def: &Definition) -> String {
    let mut text = format!("  Declared by  : {}\n", def.declaration_file);
    if let Some(root) = idl.root() {
        text.push_str(&format!(
            "  Rooting type : {} ({})\n",
            root.def.fully_qualified_name(),
            root.def.declaration_file
        ));
    }
    text
}

/// The path of the file of a type; `file` is its name with the extension.
///
/// Upstream creates the directories of the namespace in the working directory
/// instead of the output directory, and writes nothing if they are missing in
/// the latter. That is not reproduced.
pub(super) fn path(def: &Definition, file: &str) -> String {
    let mut path = def.namespace.join("/");
    if !path.is_empty() {
        path.push('/');
    }
    path + file
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_doubles_without_exponent() {
        // Arrange
        let cases = [
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (100.0, "100.0"),
            (1e-7, "0.0000001"),
            (1e-13, "0.0"),
            (3.14159, "3.14159"),
            (f64::NEG_INFINITY, "-inf"),
            (f64::NAN, "nan"),
        ];

        for (value, expected) in cases {
            // Act
            let text = double_text(value);

            // Assert
            assert_eq!(text, expected);
        }
    }
}
