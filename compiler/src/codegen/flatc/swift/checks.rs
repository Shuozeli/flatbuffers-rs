//! Schemas for which upstream writes code that does not compile, silently
//! loses data, or stops with an assertion.

use std::collections::{HashMap, HashSet};

use crate::schema::resolved::ResolvedSchema;

use super::super::model::Idl;
use super::super::namer::IdlNamer;
use super::super::options::IdlOptions;
use super::{variant_name, KEYWORDS};
use crate::codegen::idl_model::{
    self, default_integer, enum_members, has_attribute, is_optional_scalar, Capabilities,
    EscapeOrder, FieldShape, Namer,
};
use crate::codegen::{should_generate, CodeGenError, SwiftCodeGenOptions};

const NAMER: Namer = Namer {
    order: EscapeOrder::AfterCase,
    keywords: KEYWORDS,
};

const CAPABILITIES: Capabilities = Capabilities {
    language: "Swift",
    string_and_vector_defaults: true,
    reserved_types: &[],
    global_types_from_namespaces: true,
};

pub(super) fn check_schema(schema: &ResolvedSchema, opts: &IdlOptions) -> Result<(), CodeGenError> {
    idl_model::check_supported(schema, &opts.gen_only_files, &NAMER, &CAPABILITIES)
}

pub(super) fn check_model(idl: &Idl<'_>, namer: &IdlNamer) -> Result<(), CodeGenError> {
    for def in idl.enums.iter().filter(|def| !def.def.generated) {
        if def.vals.is_empty() {
            return Err(CodeGenError::Unsupported(format!(
                "enum '{}' has no values, which a Swift enum cannot represent",
                def.name()
            )));
        }
        if let Some(val) = def.repeated_val() {
            return Err(CodeGenError::Unsupported(format!(
                "enum value '{}.{}' has the number of another value, which a Swift enum cannot \
                 represent",
                def.name(),
                val.name
            )));
        }
        let mut cases: HashMap<String, &str> = HashMap::new();
        for val in &def.vals {
            let case = variant_name(namer, val);
            if let Some(other) = cases.insert(case.clone(), &val.name) {
                return Err(CodeGenError::Unsupported(format!(
                    "enum values '{0}.{other}' and '{0}.{1}' have the same Swift name '{case}'",
                    def.name(),
                    val.name,
                )));
            }
        }
    }
    for def in idl.structs.iter().filter(|def| !def.def.generated) {
        for field in def.fields.iter().filter(|_| def.fixed) {
            if field.padding >= 16 {
                return Err(CodeGenError::Unsupported(format!(
                    "struct '{}': {} bytes of padding after field '{}' cannot be expressed in \
                     Swift",
                    def.def.fully_qualified_name(),
                    field.padding,
                    field.name()
                )));
            }
        }
    }
    Ok(())
}

/// What the code for `schema` cannot represent, whatever the options are.
pub(crate) fn warnings(
    schema: &ResolvedSchema,
    gen_only_files: &Option<HashSet<String>>,
) -> Vec<String> {
    let mut warnings = name_warnings(schema, gen_only_files);
    for enum_def in &schema.enums {
        if should_generate(enum_def.declaration_file.as_deref(), gen_only_files)
            && has_attribute(enum_def.attributes.as_ref(), "bit_flags")
        {
            warnings.push(format!(
                "bit_flags enum '{}' becomes a plain Swift enum: combined flags in a table \
                 read as the field's default",
                enum_def.name
            ));
        }
    }
    for obj in schema.objects.iter().filter(|o| !o.is_struct) {
        if !should_generate(obj.declaration_file.as_deref(), gen_only_files) {
            continue;
        }
        for field in obj.fields.iter().filter(|f| !f.is_deprecated) {
            let enum_def = FieldShape::of(field)
                .ok()
                .filter(|shape| shape.is_scalar() && !is_optional_scalar(field))
                .and_then(|shape| shape.value().enum_def(schema));
            let Some(enum_def) = enum_def else { continue };
            let default = default_integer(field);
            if !enum_members(enum_def).iter().any(|m| m.value == default) {
                warnings.push(format!(
                    "field '{}.{}': default {default} is not a member of enum '{}'; in Swift an \
                     absent field reads as the first member",
                    obj.fully_qualified_name(),
                    field.name,
                    enum_def.name
                ));
            }
        }
    }
    warnings
}

/// Names that upstream does not escape, though the result does not compile.
fn name_warnings(schema: &ResolvedSchema, gen_only_files: &Option<HashSet<String>>) -> Vec<String> {
    let mut warnings = Vec::new();
    for enum_def in &schema.enums {
        if !should_generate(enum_def.declaration_file.as_deref(), gen_only_files) {
            continue;
        }
        for val in &enum_def.values {
            let case = val.name.to_ascii_lowercase();
            if matches!(case.as_str(), "max" | "min") {
                warnings.push(format!(
                    "'{}.{}' has the name of a property that every enum gets; {DOES_NOT_COMPILE}",
                    enum_def.name, val.name
                ));
            }
        }
    }
    for obj in &schema.objects {
        if !should_generate(obj.declaration_file.as_deref(), gen_only_files) {
            continue;
        }
        for field in obj.fields.iter().filter(|f| !f.is_deprecated) {
            if NAMER.field(field) == "as" {
                warnings.push(format!(
                    "field '{}.{}' is a keyword; {DOES_NOT_COMPILE}",
                    obj.fully_qualified_name(),
                    field.name
                ));
            }
        }
    }
    warnings
}

const DOES_NOT_COMPILE: &str = "the generated code does not compile, as with the official flatc";

/// Fields for which the code of an optional feature does not compile or work.
/// It is the same as that of the official compiler.
pub(crate) fn option_warnings(schema: &ResolvedSchema, opts: &SwiftCodeGenOptions) -> Vec<String> {
    let mut warnings = Vec::new();
    for obj in schema.objects.iter().filter(|obj| !obj.is_struct) {
        if !should_generate(obj.declaration_file.as_deref(), &opts.gen_only_files) {
            continue;
        }
        let table = obj.fully_qualified_name();
        if opts.gen_object_api && obj.name == "T" {
            warnings.push(format!(
                "--gen-object-api: table '{table}' hides the generic type T; {DOES_NOT_COMPILE}"
            ));
        }
        for field in obj.fields.iter().filter(|f| !f.is_deprecated) {
            let Ok(shape) = FieldShape::of(field) else {
                continue;
            };
            let name = &field.name;
            let is_enum = shape.is_scalar() && shape.value().enum_def(schema).is_some();
            if opts.gen_object_api && is_enum && is_optional_scalar(field) {
                warnings.push(format!(
                    "--gen-object-api: '{table}.{name}' is an optional enum; {DOES_NOT_COMPILE}"
                ));
            }
            let is_union_vector =
                matches!(shape, FieldShape::Vector(_)) && shape.value().is_union();
            if opts.gen_json_emit && is_union_vector && NAMER.field(field) != "characters" {
                warnings.push(format!(
                    "--gen-json-emit: '{table}.{name}' is a vector of unions that is not called \
                     'characters'; {DOES_NOT_COMPILE}"
                ));
            }
        }
    }
    warnings
}
