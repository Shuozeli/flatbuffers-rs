//! Semantic analysis of parsed schemas.
//!
//! The parser leaves names and values as they are written. The analyzer finds
//! out what they stand for and checks them ([`crate::resolver`]), computes the
//! layout of structs, and returns a schema that is ready for code generation.

use crate::error::{AnalyzeError, Result};
use crate::parser::ParseOutput;
use crate::resolver;
use crate::schema::{self as schema, resolved::ResolvedSchema, Attributes, BaseType};
use crate::struct_layout;

/// Analyze a parsed schema, resolving type references, assigning enum values,
/// computing struct layouts, and validating correctness.
///
/// Returns a fully resolved `ResolvedSchema` ready for code generation.
///
/// # Errors
///
/// Returns `AnalyzeError` if any validation step fails. Errors carry `Span`
/// information (file, line, column) whenever available.
pub fn analyze(output: ParseOutput) -> Result<ResolvedSchema> {
    let ParseOutput { mut schema, state } = output;

    // Prevents OOM on malicious input.
    validate_schema_size_limits(&schema)?;
    resolver::resolve(&mut schema, &state)?;
    // Also finds structs that contain themselves.
    struct_layout::compute_struct_layouts(&mut schema)?;
    schema.advanced_features = advanced_features(&schema);

    ResolvedSchema::try_from(schema).map_err(|e| AnalyzeError::InternalError(e.to_string()))
}

/// The features that a reader of the binary schema must know, as marked by
/// `flatc`.
fn advanced_features(schema: &schema::Schema) -> schema::AdvancedFeatures {
    let mut features = schema::AdvancedFeatures::default();
    for field in schema.objects.iter().flat_map(|object| &object.fields) {
        let ty = field.type_.as_ref();
        let base_type = ty.and_then(|ty| ty.base_type);
        let base_type = base_type.unwrap_or(BaseType::BASE_TYPE_NONE);
        let element = ty.and_then(|ty| ty.element_type);
        if base_type == BaseType::BASE_TYPE_ARRAY {
            features.set(schema::AdvancedFeatures::ADVANCED_ARRAY_FEATURES);
        }
        if base_type == BaseType::BASE_TYPE_VECTOR && element == Some(BaseType::BASE_TYPE_UNION) {
            features.set(schema::AdvancedFeatures::ADVANCED_UNION_FEATURES);
        }
        if base_type.is_scalar() && field.is_optional {
            features.set(schema::AdvancedFeatures::OPTIONAL_SCALARS);
        }
        if !base_type.is_scalar() && field.default_string.is_some() {
            features.set(schema::AdvancedFeatures::DEFAULT_VECTORS_AND_STRINGS);
        }
    }
    features
}

// ---------------------------------------------------------------------------
// Schema size limits (G3.20)
// ---------------------------------------------------------------------------

const MAX_OBJECTS: usize = 10_000;
const MAX_ENUMS: usize = 10_000;
const MAX_TOTAL_FIELDS: usize = 100_000;
const MAX_TOTAL_ENUM_VALUES: usize = 100_000;

fn validate_schema_size_limits(schema: &schema::Schema) -> Result<()> {
    if schema.objects.len() > MAX_OBJECTS {
        return Err(AnalyzeError::SchemaSizeLimitExceeded {
            detail: format!(
                "{} objects exceeds limit of {MAX_OBJECTS}",
                schema.objects.len()
            ),
        });
    }

    if schema.enums.len() > MAX_ENUMS {
        return Err(AnalyzeError::SchemaSizeLimitExceeded {
            detail: format!("{} enums exceeds limit of {MAX_ENUMS}", schema.enums.len()),
        });
    }

    let total_fields: usize = schema.objects.iter().map(|o| o.fields.len()).sum();
    if total_fields > MAX_TOTAL_FIELDS {
        return Err(AnalyzeError::SchemaSizeLimitExceeded {
            detail: format!("{total_fields} total fields exceeds limit of {MAX_TOTAL_FIELDS}"),
        });
    }

    let total_enum_values: usize = schema.enums.iter().map(|e| e.values.len()).sum();
    if total_enum_values > MAX_TOTAL_ENUM_VALUES {
        return Err(AnalyzeError::SchemaSizeLimitExceeded {
            detail: format!(
                "{total_enum_values} total enum values exceeds limit of {MAX_TOTAL_ENUM_VALUES}"
            ),
        });
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Private leak validation (--no-leak-private-annotation)
// ---------------------------------------------------------------------------

fn has_private_attr(attrs: Option<&Attributes>) -> bool {
    attrs.is_some_and(|a| {
        a.entries
            .iter()
            .any(|kv| kv.key.as_deref() == Some("private"))
    })
}

/// Check that public types do not expose private types through their fields.
///
/// Matches C++ flatc `CheckPrivateLeak()`: for each struct/table, if it is NOT
/// private but a field's type (enum or struct/table) IS private, that's an error.
/// Similarly for union types: if a union is not private but a variant's struct is.
pub fn check_private_leak(schema: &ResolvedSchema) -> Result<()> {
    // Check struct/table fields
    for obj in &schema.objects {
        let obj_name = &obj.name;
        let obj_is_private = has_private_attr(obj.attributes.as_ref());

        for field in &obj.fields {
            let ty = &field.type_;
            let field_type_bt = ty.base_type;
            match field_type_bt {
                BaseType::BASE_TYPE_TABLE | BaseType::BASE_TYPE_STRUCT => {
                    if let Some(idx) = ty.index {
                        if let Some(ref_obj) = schema.objects.get(idx as usize) {
                            if !obj_is_private && has_private_attr(ref_obj.attributes.as_ref()) {
                                return Err(AnalyzeError::PrivateLeak {
                                    public_type: obj_name.to_string(),
                                    private_type: ref_obj.name.clone(),
                                });
                            }
                        }
                    }
                }
                _ => {
                    // Check enum types via index
                    if let Some(idx) = ty.index {
                        if let Some(ref_enum) = schema.enums.get(idx as usize) {
                            if !ref_enum.is_union
                                && !obj_is_private
                                && has_private_attr(ref_enum.attributes.as_ref())
                            {
                                return Err(AnalyzeError::PrivateLeak {
                                    public_type: obj_name.to_string(),
                                    private_type: ref_enum.name.clone(),
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    // Check union variants
    for enum_def in &schema.enums {
        if !enum_def.is_union {
            continue;
        }
        let enum_name = &enum_def.name;
        let enum_is_private = has_private_attr(enum_def.attributes.as_ref());

        for val in &enum_def.values {
            if let Some(ref union_type) = val.union_type {
                let bt = union_type.base_type;
                if bt == BaseType::BASE_TYPE_TABLE || bt == BaseType::BASE_TYPE_STRUCT {
                    if let Some(idx) = union_type.index {
                        if let Some(ref_obj) = schema.objects.get(idx as usize) {
                            if !enum_is_private && has_private_attr(ref_obj.attributes.as_ref()) {
                                return Err(AnalyzeError::PrivateLeak {
                                    public_type: enum_name.to_string(),
                                    private_type: ref_obj.name.clone(),
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(())
}
