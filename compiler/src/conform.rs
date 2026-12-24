//! Schema backwards-compatibility checking (--conform).
//!
//! Validates that a "current" schema is a backwards-compatible evolution of a
//! "base" schema. Used in CI/CD to prevent breaking changes.

use flatc_rs_schema::resolved::{
    ResolvedEnum, ResolvedField, ResolvedObject, ResolvedSchema, ResolvedType,
};
use flatc_rs_schema::BaseType;

/// A single conformance violation.
#[derive(Debug, Clone)]
pub struct ConformError {
    pub message: String,
}

impl std::fmt::Display for ConformError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

/// Check that `current` is a backwards-compatible evolution of `base`, by the
/// rules of `flatc --conform`.
///
/// Fields and enum values may be renamed, and types may be removed. Returns
/// Ok(()) if compatible, or a list of violations.
pub fn check_conform(
    current: &ResolvedSchema,
    base: &ResolvedSchema,
) -> Result<(), Vec<ConformError>> {
    let mut messages = Vec::new();
    for object in &current.objects {
        let name = object.fully_qualified_name();
        let base_object = base
            .objects
            .iter()
            .find(|o| o.fully_qualified_name() == name);
        if let Some(base_object) = base_object {
            check_object(&mut messages, &name, (current, object), (base, base_object));
        }
    }
    for enum_def in &current.enums {
        let name = enum_name(enum_def);
        if let Some(base_enum) = base.enums.iter().find(|e| enum_name(e) == name) {
            check_enum(&mut messages, &name, enum_def, base_enum);
        }
    }
    if messages.is_empty() {
        return Ok(());
    }
    Err(messages
        .into_iter()
        .map(|message| ConformError { message })
        .collect())
}

fn enum_name(enum_def: &ResolvedEnum) -> String {
    let namespace = enum_def.namespace.as_ref();
    match namespace.and_then(|n| n.namespace.as_deref()) {
        Some(namespace) if !namespace.is_empty() => format!("{namespace}.{}", enum_def.name),
        _ => enum_def.name.clone(),
    }
}

/// An object and the schema it is from, which its types refer to.
type Object<'a> = (&'a ResolvedSchema, &'a ResolvedObject);

fn check_object(
    messages: &mut Vec<String>,
    name: &str,
    (schema, object): Object<'_>,
    (base_schema, base_object): Object<'_>,
) {
    if object.is_struct != base_object.is_struct {
        let kind = |o: &ResolvedObject| if o.is_struct { "struct" } else { "table" };
        messages.push(format!(
            "{name} changed from {} to {}",
            kind(base_object),
            kind(object)
        ));
        return;
    }

    let same_type = |a: &ResolvedField, b: &ResolvedField| {
        type_key(schema, &a.type_) == type_key(base_schema, &b.type_)
    };
    let mut renamed = Vec::new();
    for field in &object.fields {
        let field_name = &field.name;
        if let Some(base_field) = base_object.fields.iter().find(|f| f.name == *field_name) {
            if position(object, field) != position(base_object, base_field) {
                messages.push(format!("offsets differ for field: {name}.{field_name}"));
            } else if !same_type(field, base_field) {
                messages.push(format!("types differ for field: {name}.{field_name}"));
            } else if field.is_offset_64 != base_field.is_offset_64 {
                messages.push(format!(
                    "offset types differ for field: {name}.{field_name}"
                ));
            } else if default_key(field) != default_key(base_field) {
                messages.push(format!("defaults differ for field: {name}.{field_name}"));
            }
            continue;
        }
        let base_field = base_object
            .fields
            .iter()
            .find(|f| position(base_object, f) == position(object, field));
        if let Some(base_field) = base_field {
            renamed.push(&base_field.name);
            if !same_type(field, base_field) {
                messages.push(format!(
                    "field renamed to different type: {name}.{field_name} \
                     (renamed from {name}.{})",
                    base_field.name
                ));
            }
        }
    }
    for base_field in &base_object.fields {
        let is_kept = object.fields.iter().any(|f| f.name == base_field.name);
        if !is_kept && !renamed.contains(&&base_field.name) {
            messages.push(format!("field deleted: {name}.{}", base_field.name));
        }
    }
}

/// Where a field is stored: the byte offset in a struct, the id in a table.
fn position(object: &ResolvedObject, field: &ResolvedField) -> Option<u32> {
    if object.is_struct {
        field.offset
    } else {
        field.id
    }
}

/// What a type is, with the name of the type it refers to. Indexes cannot be
/// compared, as they differ between schemas.
fn type_key<'a>(
    schema: &'a ResolvedSchema,
    ty: &ResolvedType,
) -> (BaseType, Option<BaseType>, Option<u32>, Option<&'a str>) {
    let element = ty.element_type.unwrap_or(ty.base_type);
    let index = ty.index.and_then(|index| usize::try_from(index).ok());
    // The type field of a union does not count as changed with the underlying
    // type of the union, which is compared itself.
    let enum_def = index.and_then(|index| schema.enums.get(index));
    let is_union = enum_def.is_some_and(|enum_def| enum_def.is_union);
    let reflected = |base_type: BaseType| {
        if is_union && base_type.is_scalar() {
            BaseType::BASE_TYPE_U_TYPE
        } else {
            base_type
        }
    };
    let name = index.and_then(|index| match element {
        BaseType::BASE_TYPE_TABLE | BaseType::BASE_TYPE_STRUCT => {
            schema.objects.get(index).map(|o| o.name.as_str())
        }
        _ => schema.enums.get(index).map(|e| e.name.as_str()),
    });
    let length = ty.fixed_length;
    let element_type = ty.element_type.map(reflected);
    (reflected(ty.base_type), element_type, length, name)
}

/// The default, with absent and explicit zeros the same.
fn default_key(field: &ResolvedField) -> (bool, i64, u64, Option<&str>) {
    (
        field.is_optional && field.type_.base_type.is_scalar(),
        field.default_integer.unwrap_or(0),
        field.default_real.unwrap_or(0.0).to_bits(),
        field.default_string.as_deref(),
    )
}

fn check_enum(
    messages: &mut Vec<String>,
    name: &str,
    enum_def: &ResolvedEnum,
    base_enum: &ResolvedEnum,
) {
    for value in &enum_def.values {
        let base_value = base_enum.values.iter().find(|v| v.name == value.name);
        if base_value.is_some_and(|base_value| base_value.value != value.value) {
            messages.push(format!("values differ for enum: {}", value.name));
        }
    }
    let kind = if enum_def.is_union { "union" } else { "enum" };
    if enum_def.is_union != base_enum.is_union
        || enum_def.underlying_type.base_type != base_enum.underlying_type.base_type
    {
        messages.push(format!("underlying type differ for {kind}: {name}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile_single;

    fn compile(src: &str) -> ResolvedSchema {
        compile_single(src).unwrap().schema
    }

    #[test]
    fn compatible_evolution_adding_fields() {
        let base = compile("table Foo { a:int; } root_type Foo;");
        let current = compile("table Foo { a:int; b:string; } root_type Foo;");
        assert!(check_conform(&current, &base).is_ok());
    }

    #[test]
    fn compatible_evolution_adding_enum_values() {
        let base =
            compile("enum Color:byte { Red = 0, Green = 1 } table T { c:Color; } root_type T;");
        let current = compile(
            "enum Color:byte { Red = 0, Green = 1, Blue = 2 } table T { c:Color; } root_type T;",
        );
        assert!(check_conform(&current, &base).is_ok());
    }

    #[test]
    fn error_removed_field() {
        let base = compile("table Foo { a:int; b:string; } root_type Foo;");
        let current = compile("table Foo { a:int; } root_type Foo;");
        let errs = check_conform(&current, &base).unwrap_err();
        assert!(errs
            .iter()
            .any(|e| e.message.contains("field deleted: Foo.b")));
    }

    #[test]
    fn a_type_may_be_removed() {
        let base = compile("table Foo { a:int; } table Bar { x:int; } root_type Foo;");
        let current = compile("table Foo { a:int; } root_type Foo;");
        assert!(check_conform(&current, &base).is_ok());
    }

    #[test]
    fn a_type_declared_before_the_others_is_compatible() {
        let base = compile("table Bar { x:int; } table Foo { a:Bar; }");
        let current = compile("table New { x:int; } table Bar { x:int; } table Foo { a:Bar; }");
        assert!(check_conform(&current, &base).is_ok());
    }

    #[test]
    fn error_changed_field_type() {
        let base = compile("table Foo { a:int; } root_type Foo;");
        let current = compile("table Foo { a:string; } root_type Foo;");
        let errs = check_conform(&current, &base).unwrap_err();
        assert!(errs
            .iter()
            .any(|e| e.message.contains("types differ for field: Foo.a")));
    }

    #[test]
    fn an_enum_value_may_be_removed() {
        let base = compile("enum Color:byte { Red, Green, Blue }");
        let current = compile("enum Color:byte { Red, Green }");
        assert!(check_conform(&current, &base).is_ok());
    }

    #[test]
    fn error_changed_enum_value() {
        let base =
            compile("enum Color:byte { Red = 0, Green = 1 } table T { c:Color; } root_type T;");
        let current =
            compile("enum Color:byte { Red = 0, Green = 2 } table T { c:Color; } root_type T;");
        let errs = check_conform(&current, &base).unwrap_err();
        assert!(errs
            .iter()
            .any(|e| e.message == "values differ for enum: Green"));
    }

    #[test]
    fn error_struct_to_table() {
        let base = compile("struct Pos { x:float; y:float; } table T { p:Pos; } root_type T;");
        let current = compile("table Pos { x:float; y:float; } table T { p:Pos; } root_type T;");
        let errs = check_conform(&current, &base).unwrap_err();
        assert!(errs
            .iter()
            .any(|e| e.message.contains("changed from struct to table")));
    }
}
