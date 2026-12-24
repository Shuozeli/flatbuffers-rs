//! Semantic analysis pipeline for parsed FlatBuffers schemas.
//!
//! The analyzer transforms an unresolved `Schema` (produced by the parser, where
//! user-defined types are just name strings) into a fully resolved schema ready
//! for code generation. It runs 8 sequential steps, each depending on the
//! results of the previous:
//!
//! 1. **Build type index** -- Collect all type names into a lookup table.
//!    Detects duplicate names. After this step, every type name can be mapped
//!    to its position in `schema.objects` or `schema.enums`.
//!
//! 2. **Resolve field types** -- Walk every field in every object and resolve
//!    `unresolved_name` strings to concrete `BaseType` + `index` pairs using
//!    the type index. After this step, all `Type.index` values point to the
//!    correct object or enum.
//!
//! 2b. **Insert union type fields** -- For each union or vector-of-union field
//!     in a table, insert a companion `_type` discriminator field. Vector
//!     unions receive a vector of the union's underlying scalar type.
//!
//! 3. **Assign enum values** -- Walk every enum and assign sequential integer
//!    values to variants that lack explicit values. Validates ranges against
//!    the underlying type (e.g., byte values must fit in 0..255).
//!
//! 4. **Resolve union variant types** -- For each union, resolve variant type
//!    names to concrete object references.
//!
//! 5. **Resolve root type** -- If `root_type` was declared, find the matching
//!    table in the schema and set `schema.root_table`.
//!
//! 6. **Resolve RPC types** -- For each RPC service call, resolve the request
//!    and response type names to concrete table references.
//!
//! 7. **Validate schema** -- Run constraint checks: field ID validity, key
//!    attributes, struct field restrictions, bitflags ranges, force_align
//!    validity, etc. This is where most user-facing errors are reported.
//!
//! 8. **Compute struct layouts** -- Topologically sort structs (leaf-first),
//!    then compute byte_size, min_align, field offsets, and padding for each.
//!    Detects circular struct dependencies.

use std::collections::HashSet;

use crate::error::{AnalyzeError, Result};
use crate::struct_layout;
use crate::type_index::{TypeIndex, TypeRef};
use flatc_rs_parser::{ParseOutput, ParserState};
use flatc_rs_schema::{self as schema, resolved::ResolvedSchema, Attributes, BaseType};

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
    schema
        .declared_attributes
        .clone_from(&state.declared_attributes);

    // G3.20: Validate schema size limits to prevent OOM on malicious input
    validate_schema_size_limits(&schema)?;

    // 1. Build type index (also checks for duplicate names)
    let index = TypeIndex::build(&schema)?;

    // 1b. Fields named like a type that is declared before them
    validate_field_names(&schema, &index)?;

    // 2. Resolve type references in object fields
    resolve_field_types(&mut schema, &index)?;

    // 2b. Insert companion _type fields for union fields in tables
    insert_union_type_fields(&mut schema)?;
    apply_64_bit_offsets(&mut schema)?;
    apply_default_cpp_pointers(&mut schema);

    // 3. Assign sequential enum values
    assign_enum_values(&mut schema)?;
    apply_bit_flags(&mut schema)?;

    // 3b. Resolve defaults written as enum value names to integers. Enum values
    //     are only known after step 3.
    resolve_enum_defaults(&mut schema)?;
    check_field_values(&schema)?;
    remove_struct_defaults(&mut schema)?;

    // 4. Resolve union variant types
    resolve_union_types(&mut schema, &index)?;

    // 5. Resolve root type
    resolve_root_type(&mut schema, &state, &index)?;

    // 6. Resolve RPC request/response types
    resolve_rpc_types(&mut schema, &index)?;
    validate_rpc_names(&schema)?;

    // 7. Validate schema constraints
    validate_schema(&schema, &state)?;

    // 8. Compute struct layouts (includes circular struct detection via topological sort)
    struct_layout::compute_struct_layouts(&mut schema)?;

    schema.advanced_features = advanced_features(&schema);

    // Convert to resolved schema with non-optional guarantees.
    let resolved =
        ResolvedSchema::try_from(schema).map_err(|e| AnalyzeError::InternalError(e.to_string()))?;
    Ok(resolved)
}

/// The features that a reader of the binary schema must know, as marked by
/// `flatc`.
fn advanced_features(schema: &schema::Schema) -> schema::AdvancedFeatures {
    let mut features = schema::AdvancedFeatures::default();
    for field in schema.objects.iter().flat_map(|object| &object.fields) {
        let base_type = field_base_type(field);
        let element = field.type_.as_ref().and_then(|ty| ty.element_type);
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
// Pre-computed type metadata (avoids borrow issues during mutation)
// ---------------------------------------------------------------------------

struct TypeMetadata {
    obj_is_struct: Vec<bool>,
    enum_is_union: Vec<bool>,
    enum_underlying: Vec<Option<BaseType>>,
}

impl TypeMetadata {
    fn from_schema(schema: &schema::Schema) -> Self {
        Self {
            obj_is_struct: schema.objects.iter().map(|o| o.is_struct).collect(),
            enum_is_union: schema.enums.iter().map(|e| e.is_union).collect(),
            enum_underlying: schema
                .enums
                .iter()
                .map(|e| e.underlying_type.as_ref().and_then(|t| t.base_type))
                .collect(),
        }
    }
}

// ---------------------------------------------------------------------------
// Type resolution
// ---------------------------------------------------------------------------

/// Resolve unresolved type references in all object fields, setting both
/// the correct `index` and `base_type`.
fn resolve_field_types(schema: &mut schema::Schema, index: &TypeIndex) -> Result<()> {
    let meta = TypeMetadata::from_schema(schema);

    for obj_idx in 0..schema.objects.len() {
        let current_ns = schema.objects[obj_idx]
            .namespace
            .as_ref()
            .and_then(|n| n.namespace.as_deref())
            .map(|s| s.to_string());
        let obj_name = schema.objects[obj_idx]
            .name
            .as_deref()
            .unwrap_or("")
            .to_string();

        for field_idx in 0..schema.objects[obj_idx].fields.len() {
            let field_name = schema.objects[obj_idx].fields[field_idx]
                .name
                .as_deref()
                .unwrap_or("")
                .to_string();

            if let Some(ty) = schema.objects[obj_idx].fields[field_idx].type_.as_mut() {
                resolve_type(
                    ty,
                    current_ns.as_deref(),
                    index,
                    &meta,
                    (obj_idx, &obj_name),
                    &field_name,
                )?;
            }
        }
    }
    Ok(())
}

/// Insert companion `_type` fields for union fields and union vectors in tables.
///
/// In FlatBuffers, each union field in a table implicitly creates a companion
/// discriminant field with a `_type` suffix. A vector of unions similarly
/// creates a vector of discriminants.
///
/// This function inserts these companion fields after type resolution, adjusting
/// field IDs so the discriminant precedes its union value in the vtable.
fn insert_union_type_fields(schema: &mut schema::Schema) -> Result<()> {
    for obj_idx in 0..schema.objects.len() {
        if schema.objects[obj_idx].is_struct {
            continue; // structs can't have union fields
        }

        // Collect positions where we need to insert companion fields.
        // We process from back to front to avoid invalidating indices.
        let mut insertions: Vec<(usize, schema::Field)> = Vec::new();

        for field_idx in 0..schema.objects[obj_idx].fields.len() {
            let bt = schema.objects[obj_idx].fields[field_idx]
                .type_
                .as_ref()
                .and_then(|t| t.base_type)
                .unwrap_or(BaseType::BASE_TYPE_NONE);

            let element_type = schema.objects[obj_idx].fields[field_idx]
                .type_
                .as_ref()
                .and_then(|t| t.element_type)
                .unwrap_or(BaseType::BASE_TYPE_NONE);
            let is_union = bt == BaseType::BASE_TYPE_UNION;
            let is_union_vector =
                bt == BaseType::BASE_TYPE_VECTOR && element_type == BaseType::BASE_TYPE_UNION;

            if is_union || is_union_vector {
                let union_field = &schema.objects[obj_idx].fields[field_idx];
                let union_name = union_field.name.as_deref().unwrap_or("");
                let union_field_id = union_field.id;
                let enum_index = union_field.type_.as_ref().and_then(|t| t.index);

                // Reject union fields with explicit id: 0 early, since the
                // companion _type field would need id: -1 which is invalid.
                if union_field_id == Some(0) {
                    let table_name = schema.objects[obj_idx]
                        .name
                        .as_deref()
                        .unwrap_or("")
                        .to_string();
                    return Err(AnalyzeError::UnionFieldIdZero {
                        table_name,
                        field_name: union_name.to_string(),
                        span: union_field.span.clone(),
                    });
                }

                // Determine underlying type of the union enum
                let underlying_bt = enum_index
                    .and_then(|idx| {
                        let idx = idx as usize;
                        if idx < schema.enums.len() {
                            schema.enums[idx]
                                .underlying_type
                                .as_ref()
                                .and_then(|t| t.base_type)
                        } else {
                            None
                        }
                    })
                    .unwrap_or(BaseType::BASE_TYPE_U_BYTE);

                let companion_name = format!("{union_name}_type");
                // Skip if a field with this name already exists
                let mut fields = schema.objects[obj_idx].fields.iter();
                if fields.any(|field| field.name.as_ref() == Some(&companion_name)) {
                    continue;
                }

                let companion_type = if is_union_vector {
                    schema::Type {
                        base_type: Some(BaseType::BASE_TYPE_VECTOR),
                        base_size: Some(4),
                        element_type: Some(underlying_bt),
                        element_size: scalar_size(underlying_bt),
                        index: enum_index,
                        ..schema::Type::default()
                    }
                } else {
                    schema::Type {
                        base_type: Some(underlying_bt),
                        base_size: scalar_size(underlying_bt),
                        index: enum_index,
                        ..schema::Type::default()
                    }
                };

                let mut type_field = schema::Field {
                    name: Some(companion_name),
                    type_: Some(companion_type),
                    is_deprecated: union_field.is_deprecated,
                    ..Default::default()
                };
                // For tables with explicit IDs, the companion type field
                // gets the ID immediately before the union value field.
                if let Some(uid) = union_field_id {
                    type_field.id = Some(uid - 1);
                }

                insertions.push((field_idx, type_field));
            }
        }

        // Insert from back to front to preserve indices
        for (pos, type_field) in insertions.into_iter().rev() {
            schema.objects[obj_idx].fields.insert(pos, type_field);
        }

        // Re-assign field IDs sequentially for tables (unless they have explicit IDs)
        let has_explicit_ids = schema.objects[obj_idx]
            .fields
            .iter()
            .any(|f| f.id.is_some());
        if !has_explicit_ids {
            for (i, field) in schema.objects[obj_idx].fields.iter_mut().enumerate() {
                field.id = Some(i as u32);
            }
        }
    }
    Ok(())
}

/// Fully resolve a single Type: lookup by name, set index, and correct base_type.
fn resolve_type(
    ty: &mut schema::Type,
    current_ns: Option<&str>,
    index: &TypeIndex,
    meta: &TypeMetadata,
    (obj_idx, obj_name): (usize, &str),
    field_name: &str,
) -> Result<()> {
    let bt = ty.base_type.unwrap_or(BaseType::BASE_TYPE_NONE);

    // Vector/array with user-defined element type
    if bt == BaseType::BASE_TYPE_VECTOR || bt == BaseType::BASE_TYPE_ARRAY {
        if let Some(name) = ty.unresolved_name.take() {
            let type_ref = index
                .resolve_for_object(&name, current_ns, obj_idx)
                .ok_or_else(|| AnalyzeError::UnresolvedType {
                    name: name.clone(),
                    context: format!("{obj_name}.{field_name} (element type)"),
                    span: ty.span.clone(),
                })?;

            match type_ref {
                TypeRef::Object(idx) => {
                    ty.index = Some(idx as i32);
                    if meta.obj_is_struct[idx] {
                        ty.element_type = Some(BaseType::BASE_TYPE_STRUCT);
                    } else {
                        ty.element_type = Some(BaseType::BASE_TYPE_TABLE);
                    }
                    ty.element_size = Some(4);
                }
                TypeRef::Enum(idx) => {
                    ty.index = Some(idx as i32);
                    if meta.enum_is_union[idx] {
                        ty.element_type = Some(BaseType::BASE_TYPE_UNION);
                    } else if let Some(ubt) = meta.enum_underlying[idx] {
                        ty.element_type = Some(ubt);
                        if let Some(size) = scalar_size(ubt) {
                            ty.element_size = Some(size);
                        }
                    }
                }
            }
        }
        return Ok(());
    }

    // Direct user-defined type reference
    if let Some(name) = ty.unresolved_name.take() {
        let type_ref = index
            .resolve_for_object(&name, current_ns, obj_idx)
            .ok_or_else(|| AnalyzeError::UnresolvedType {
                name: name.clone(),
                context: format!("{obj_name}.{field_name}"),
                span: ty.span.clone(),
            })?;

        match type_ref {
            TypeRef::Object(idx) => {
                ty.index = Some(idx as i32);
                if meta.obj_is_struct[idx] {
                    ty.base_type = Some(BaseType::BASE_TYPE_STRUCT);
                }
                // else TABLE is already correct
            }
            TypeRef::Enum(idx) => {
                ty.index = Some(idx as i32);
                if meta.enum_is_union[idx] {
                    ty.base_type = Some(BaseType::BASE_TYPE_UNION);
                } else if let Some(ubt) = meta.enum_underlying[idx] {
                    // Enum-typed field: use underlying base type
                    ty.base_type = Some(ubt);
                    if let Some(size) = scalar_size(ubt) {
                        ty.base_size = Some(size);
                    }
                }
            }
        }
    }

    Ok(())
}

/// Returns the byte size if `bt` is a scalar type, `None` otherwise.
///
/// Delegates to [`BaseType::byte_size()`] but restricts to scalars only.
fn scalar_size(bt: BaseType) -> Option<u32> {
    if bt.is_scalar() {
        bt.byte_size()
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Enum value assignment
// ---------------------------------------------------------------------------

/// Assign sequential values to enum variants that don't have explicit values.
/// Resolve defaults written as enum value names (`c: Color = Green`) to their
/// integer value.
///
/// The parser can only record the identifier, in `default_string`; the value is
/// known once `assign_enum_values` has run. Without this step `default_integer`
/// stays `None`, and every consumer that reads it (the JSON encoder and decoder,
/// .bfbs output, the TypeScript and Python generators) treats the default as 0.
/// The encoder then omits a field whose value is the zero-valued enumerator as
/// if it were the default, and readers see the declared default instead.
///
/// `default_string` is kept: the Rust generator emits the default by name.
fn resolve_enum_defaults(schema: &mut schema::Schema) -> Result<()> {
    let enums = &schema.enums;
    for obj in &mut schema.objects {
        let table_name = obj.name.as_deref().unwrap_or("").to_string();
        for field in &mut obj.fields {
            let Some(name) = field.default_string.as_deref() else {
                continue;
            };
            let Some(ty) = field.type_.as_ref() else {
                continue;
            };
            let bt = ty.base_type.unwrap_or(BaseType::BASE_TYPE_NONE);
            // String defaults also live in default_string; only scalar fields
            // that point at an enum are resolved here.
            if !bt.is_scalar() {
                continue;
            }
            let Some(enum_def) = ty
                .index
                .and_then(|i| usize::try_from(i).ok())
                .and_then(|i| enums.get(i))
            else {
                continue;
            };
            if enum_def.is_union {
                continue;
            }
            // `Color.Green` and `ns.Color.Green` name the same value as `Green`.
            let value_of = |name: &str| {
                let short = name.rsplit('.').next().unwrap_or(name);
                enum_def
                    .values
                    .iter()
                    .find(|v| v.name.as_deref() == Some(short))
                    .and_then(|v| v.value)
            };
            // A string such as `"Read Write"` combines several values.
            match name
                .split(' ')
                .try_fold(0, |all, name| Some(all | value_of(name)?))
            {
                Some(value) => {
                    if name.contains(' ') {
                        // No single name stands for the combination.
                        field.default_string = None;
                    }
                    field.default_integer = Some(value);
                }
                None => {
                    return Err(AnalyzeError::UnknownEnumDefault {
                        field: format!("{table_name}.{}", field.name.as_deref().unwrap_or("")),
                        enum_name: enum_def.name.as_deref().unwrap_or("").to_string(),
                        value: name.to_string(),
                        span: field.span.clone(),
                    });
                }
            }
        }
    }
    Ok(())
}

/// Reject defaults and `required` where they have no meaning.
fn check_field_values(schema: &schema::Schema) -> Result<()> {
    for obj in &schema.objects {
        for field in &obj.fields {
            let base_type = field_base_type(field);
            let has_number = field.default_integer.is_some() || field.default_real.is_some();
            let is_aggregate = matches!(
                base_type,
                BaseType::BASE_TYPE_TABLE | BaseType::BASE_TYPE_STRUCT | BaseType::BASE_TYPE_UNION
            );
            let reason = match field.default_string.as_deref() {
                Some(name) if base_type.is_scalar() && !has_number => {
                    format!("cannot have the default '{name}', which is not a number")
                }
                default if is_aggregate && (has_number || default.is_some()) => {
                    "cannot have a default value".to_string()
                }
                _ if field.is_required && base_type.is_scalar() => {
                    "cannot be 'required', since it is a scalar".to_string()
                }
                _ if field.is_required && field.is_optional => {
                    "cannot be both optional and required".to_string()
                }
                _ => continue,
            };
            let table = obj.name.as_deref().unwrap_or_default();
            return Err(AnalyzeError::InvalidField {
                field: format!("{table}.{}", field.name.as_deref().unwrap_or_default()),
                reason,
                span: field.span.clone(),
            });
        }
    }
    Ok(())
}

/// The fields of a struct always have a value. Upstream allows the default 0,
/// which changes nothing.
fn remove_struct_defaults(schema: &mut schema::Schema) -> Result<()> {
    for obj in schema.objects.iter_mut().filter(|obj| obj.is_struct) {
        for field in &mut obj.fields {
            let is_zero = field.default_integer.unwrap_or(0) == 0
                && field.default_real.is_none_or(|real| real.to_bits() == 0);
            if !is_zero {
                return Err(AnalyzeError::StructDefaultValue {
                    struct_name: obj.name.clone().unwrap_or_default(),
                    field_name: field.name.clone().unwrap_or_default(),
                    span: field.span.clone(),
                });
            }
            if field_base_type(field).is_scalar() {
                field.default_integer = None;
                field.default_real = None;
                field.default_float_text = None;
                field.default_string = None;
            }
        }
    }
    Ok(())
}

fn is_bit_flags(enum_def: &schema::Enum) -> bool {
    enum_def.attributes.as_ref().is_some_and(|attributes| {
        attributes
            .entries
            .iter()
            .any(|entry| entry.key.as_deref() == Some("bit_flags"))
    })
}

/// Replace the declared bit positions of `bit_flags` enums by their values.
///
/// Every later step and consumer sees the value that is stored in a buffer, as
/// with any other enum. A `ulong` flag for bit 63 is stored by its bits.
fn apply_bit_flags(schema: &mut schema::Schema) -> Result<()> {
    for enum_def in &mut schema.enums {
        if enum_def.is_union || !is_bit_flags(enum_def) {
            continue;
        }
        validate_bitflags_values(enum_def)?;
        for value in enum_def.values.iter_mut().filter_map(|v| v.value.as_mut()) {
            *value = 1i64 << *value;
        }
    }
    Ok(())
}

fn assign_enum_values(schema: &mut schema::Schema) -> Result<()> {
    for enum_decl in &mut schema.enums {
        if enum_decl.is_union {
            continue; // union values are already assigned during parsing
        }

        let enum_name = enum_decl.name.as_deref().unwrap_or("").to_string();
        // A ulong value is stored as the i64 with the same bits.
        let is_ulong = enum_decl.underlying_type.as_ref().and_then(|t| t.base_type)
            == Some(BaseType::BASE_TYPE_U_LONG);
        let increment = |value: i64| {
            if is_ulong {
                (value as u64).checked_add(1).map(|next| next as i64)
            } else {
                value.checked_add(1)
            }
        };
        let mut last_value: Option<i64> = None;

        for eval in &mut enum_decl.values {
            let value = match (eval.value, last_value) {
                (Some(explicit), _) => explicit,
                (None, None) => 0,
                (None, Some(last)) => {
                    increment(last).ok_or_else(|| AnalyzeError::EnumValueOverflow {
                        enum_name: enum_name.clone(),
                        last_value: last,
                    })?
                }
            };
            eval.value = Some(value);
            last_value = Some(value);
        }

        // Like upstream, only the lowest number must be unique.
        let numbers = enum_decl.values.iter().filter_map(|eval| eval.value);
        let lowest = if is_ulong {
            numbers.min_by_key(|value| *value as u64)
        } else {
            numbers.min()
        };
        let mut lowest_values = enum_decl.values.iter().filter(|eval| eval.value == lowest);
        if let (Some(value), Some(repeated)) = (lowest, lowest_values.nth(1)) {
            return Err(AnalyzeError::DuplicateEnumValue {
                enum_name,
                value,
                span: repeated.span.clone(),
            });
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Union type resolution
// ---------------------------------------------------------------------------

fn resolve_union_types(schema: &mut schema::Schema, index: &TypeIndex) -> Result<()> {
    let meta = TypeMetadata::from_schema(schema);

    for enum_idx in 0..schema.enums.len() {
        if !schema.enums[enum_idx].is_union {
            continue;
        }

        let current_ns = schema.enums[enum_idx]
            .namespace
            .as_ref()
            .and_then(|n| n.namespace.as_deref())
            .map(|s| s.to_string());
        let union_name = schema.enums[enum_idx]
            .name
            .as_deref()
            .unwrap_or("")
            .to_string();

        for val_idx in 0..schema.enums[enum_idx].values.len() {
            if schema.enums[enum_idx].values[val_idx].name.as_deref() == Some("NONE") {
                continue;
            }

            let variant_name = schema.enums[enum_idx].values[val_idx]
                .name
                .as_deref()
                .unwrap_or("")
                .to_string();

            if let Some(union_type) = schema.enums[enum_idx].values[val_idx].union_type.as_mut() {
                if let Some(name) = union_type.unresolved_name.take() {
                    let type_ref =
                        index.resolve(&name, current_ns.as_deref()).ok_or_else(|| {
                            AnalyzeError::UnresolvedType {
                                name: name.clone(),
                                context: format!("union {union_name} variant {variant_name}"),
                                span: union_type.span.clone(),
                            }
                        })?;

                    match type_ref {
                        TypeRef::Object(idx) => {
                            union_type.index = Some(idx as i32);
                            if meta.obj_is_struct[idx] {
                                union_type.base_type = Some(BaseType::BASE_TYPE_STRUCT);
                            } else {
                                union_type.base_type = Some(BaseType::BASE_TYPE_TABLE);
                            }
                        }
                        TypeRef::Enum(_) => {
                            return Err(AnalyzeError::InvalidUnionVariant {
                                union_name,
                                variant: variant_name,
                                reason: "union variants must be tables or structs, not enums"
                                    .into(),
                                span: schema.enums[enum_idx].values[val_idx].span.clone(),
                            });
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Root type resolution
// ---------------------------------------------------------------------------

fn resolve_root_type(
    schema: &mut schema::Schema,
    state: &ParserState,
    index: &TypeIndex,
) -> Result<()> {
    let root_name = match &state.root_type_name {
        Some(name) => name.clone(),
        None => return Ok(()),
    };

    let type_ref = index
        .resolve(&root_name, state.root_type_namespace.as_deref())
        .ok_or_else(|| AnalyzeError::UnresolvedType {
            name: root_name.clone(),
            context: "root_type declaration".into(),
            span: state.root_type_span.clone(),
        })?;

    match type_ref {
        TypeRef::Object(idx) => {
            let obj = &schema.objects[idx];
            if obj.is_struct {
                return Err(AnalyzeError::RootTypeMustBeTable {
                    name: root_name,
                    span: state.root_type_span.clone(),
                });
            }
            schema.root_table_index = Some(idx);
            schema.root_table = Some(obj.clone());
        }
        TypeRef::Enum(_) => {
            return Err(AnalyzeError::RootTypeMustBeTable {
                name: root_name,
                span: state.root_type_span.clone(),
            });
        }
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// RPC type resolution
// ---------------------------------------------------------------------------

fn resolve_rpc_types(schema: &mut schema::Schema, index: &TypeIndex) -> Result<()> {
    for svc_idx in 0..schema.services.len() {
        let current_ns = schema.services[svc_idx]
            .namespace
            .as_ref()
            .and_then(|n| n.namespace.as_deref())
            .map(|s| s.to_string());
        let svc_name = schema.services[svc_idx]
            .name
            .as_deref()
            .unwrap_or("")
            .to_string();

        for call_idx in 0..schema.services[svc_idx].calls.len() {
            let method_name = schema.services[svc_idx].calls[call_idx]
                .name
                .as_deref()
                .unwrap_or("")
                .to_string();

            // Resolve request type
            let req_name = schema.services[svc_idx].calls[call_idx]
                .request
                .as_ref()
                .and_then(|r| r.name.as_deref())
                .map(|s| s.to_string());

            if let Some(req_name) = req_name {
                let call = &schema.services[svc_idx].calls[call_idx];
                let span = call.span.clone();
                let type_ref =
                    index
                        .resolve(&req_name, current_ns.as_deref())
                        .ok_or_else(|| AnalyzeError::UnresolvedType {
                            name: req_name.clone(),
                            context: format!("{svc_name}.{method_name} request"),
                            span: span.clone(),
                        })?;

                match type_ref {
                    TypeRef::Object(idx) => {
                        let obj = &schema.objects[idx];
                        if obj.is_struct {
                            return Err(AnalyzeError::InvalidRpcType {
                                service: svc_name.clone(),
                                method: method_name.clone(),
                                type_name: req_name,
                                span,
                            });
                        }
                        schema.services[svc_idx].calls[call_idx].request_index = Some(idx as i32);
                    }
                    TypeRef::Enum(_) => {
                        return Err(AnalyzeError::InvalidRpcType {
                            service: svc_name.clone(),
                            method: method_name.clone(),
                            type_name: req_name,
                            span,
                        });
                    }
                }
            }

            // Resolve response type
            let resp_name = schema.services[svc_idx].calls[call_idx]
                .response
                .as_ref()
                .and_then(|r| r.name.as_deref())
                .map(|s| s.to_string());

            if let Some(resp_name) = resp_name {
                let call = &schema.services[svc_idx].calls[call_idx];
                let span = call.span.clone();
                let type_ref = index
                    .resolve(&resp_name, current_ns.as_deref())
                    .ok_or_else(|| AnalyzeError::UnresolvedType {
                        name: resp_name.clone(),
                        context: format!("{svc_name}.{method_name} response"),
                        span: span.clone(),
                    })?;

                match type_ref {
                    TypeRef::Object(idx) => {
                        let obj = &schema.objects[idx];
                        if obj.is_struct {
                            return Err(AnalyzeError::InvalidRpcType {
                                service: svc_name.clone(),
                                method: method_name.clone(),
                                type_name: resp_name,
                                span,
                            });
                        }
                        schema.services[svc_idx].calls[call_idx].response_index = Some(idx as i32);
                    }
                    TypeRef::Enum(_) => {
                        return Err(AnalyzeError::InvalidRpcType {
                            service: svc_name.clone(),
                            method: method_name.clone(),
                            type_name: resp_name,
                            span,
                        });
                    }
                }
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------

/// Generated code has one class per service and one function per method.
fn validate_rpc_names(schema: &schema::Schema) -> Result<()> {
    let mut services = HashSet::new();
    for service in &schema.services {
        let namespace = service
            .namespace
            .as_ref()
            .and_then(|namespace| namespace.namespace.as_deref())
            .unwrap_or("");
        let name = service.name.as_deref().unwrap_or("");
        if !services.insert((namespace, name)) {
            return Err(AnalyzeError::DuplicateService {
                service: name.to_string(),
                span: service.span.clone(),
            });
        }
        let mut methods = HashSet::new();
        for call in &service.calls {
            let method = call.name.as_deref().unwrap_or("");
            if !methods.insert(method) {
                return Err(AnalyzeError::DuplicateRpcMethod {
                    service: name.to_string(),
                    method: method.to_string(),
                    span: call.span.clone(),
                });
            }
        }
    }
    Ok(())
}

fn validate_schema(schema: &schema::Schema, state: &ParserState) -> Result<()> {
    // File identifier must be exactly 4 bytes
    if let Some(ref ident) = schema.file_ident {
        if ident.len() != 4 {
            return Err(AnalyzeError::InvalidFileIdentifier {
                ident: ident.clone(),
                len: ident.len(),
                span: state.file_ident_span.clone(),
            });
        }
    }

    // Validate enum definitions
    for enum_def in &schema.enums {
        let enum_name = enum_def.name.as_deref().unwrap_or("");

        // Enum underlying type must be integer (not float/string/etc.)
        if !enum_def.is_union {
            validate_enum_underlying_type(enum_def)?;
        }

        // G3.3: Validate union NONE variant position and value (before duplicate
        // name check, so explicit NONE at wrong position is caught first)
        if enum_def.is_union {
            validate_union_none_variant(enum_def)?;
            validate_union_discriminants(enum_def)?;
        }

        // Check for duplicate enum value names
        validate_enum_value_names(enum_def)?;

        // Check enum values fit in underlying type; `apply_bit_flags` has
        // already checked the bit positions of bit_flags enums.
        if !enum_def.is_union && !is_bit_flags(enum_def) {
            validate_enum_value_ranges(enum_def)?;
        }

        // force_align is not valid on enums
        if let Some(attrs) = enum_def.attributes.as_ref() {
            if attrs
                .entries
                .iter()
                .any(|e| e.key.as_deref() == Some("force_align"))
            {
                return Err(AnalyzeError::ForceAlignOnNonStruct {
                    name: enum_name.to_string(),
                    span: enum_def.span.clone(),
                });
            }
        }
    }

    for obj in &schema.objects {
        let obj_name = obj.name.as_deref().unwrap_or("");
        let is_struct = obj.is_struct;

        // Check for duplicate field names
        validate_duplicate_fields(obj)?;

        validate_generated_name_clashes(obj)?;
        for field in &obj.fields {
            validate_nested_flatbuffer(obj, field)?;
            validate_cpp_attributes(obj, field)?;
            validate_enum_default(schema, obj, field)?;
        }

        // Check field id consistency: all or none must have id
        let ids_present = obj.fields.iter().filter(|f| f.id.is_some()).count();
        if ids_present > 0 && ids_present < obj.fields.len() {
            return Err(AnalyzeError::MixedIdAssignment {
                table_name: obj_name.to_string(),
                span: obj.span.clone(),
            });
        }

        // G3.1: Union fields with explicit id:0 cause collision with companion _type field
        for field in &obj.fields {
            let bt = field
                .type_
                .as_ref()
                .and_then(|t| t.base_type)
                .unwrap_or(BaseType::BASE_TYPE_NONE);
            if bt == BaseType::BASE_TYPE_UNION {
                if let Some(0) = field.id {
                    return Err(AnalyzeError::UnionFieldIdZero {
                        table_name: obj_name.to_string(),
                        field_name: field.name.as_deref().unwrap_or("").to_string(),
                        span: field.span.clone(),
                    });
                }
            }
        }

        // When all fields have explicit IDs, validate them
        if ids_present == obj.fields.len() && !obj.fields.is_empty() {
            // Check for out-of-range and duplicate IDs
            let mut id_to_field: std::collections::HashMap<u32, &str> =
                std::collections::HashMap::new();
            for field in &obj.fields {
                let raw_id = field.id.unwrap();
                let fname = field.name.as_deref().unwrap_or("");
                if raw_id > 65535 {
                    return Err(AnalyzeError::FieldIdOutOfRange {
                        table_name: obj_name.to_string(),
                        field_name: fname.to_string(),
                        id: raw_id,
                        span: field.span.clone(),
                    });
                }
                if let Some(existing) = id_to_field.get(&raw_id) {
                    return Err(AnalyzeError::DuplicateFieldId {
                        table_name: obj_name.to_string(),
                        id: raw_id,
                        field_a: existing.to_string(),
                        field_b: fname.to_string(),
                        span: field.span.clone(),
                    });
                }
                id_to_field.insert(raw_id, fname);
            }
            // Check for contiguity: IDs must be 0..N-1
            let n = obj.fields.len();
            let all_present = (0..n as u32).all(|i| id_to_field.contains_key(&i));
            if !all_present {
                return Err(AnalyzeError::NonContiguousFieldIds {
                    table_name: obj_name.to_string(),
                    expected: n,
                    span: obj.span.clone(),
                });
            }
        }

        if is_struct {
            // Empty structs are invalid
            if obj.fields.is_empty() {
                return Err(AnalyzeError::EmptyStruct {
                    name: obj_name.to_string(),
                    span: obj.span.clone(),
                });
            }

            // Validate force_align is power of 2
            validate_force_align(obj)?;

            for field in &obj.fields {
                let fname = field.name.as_deref().unwrap_or("");
                // Struct fields cannot be deprecated
                if field.is_deprecated {
                    return Err(AnalyzeError::StructDeprecatedField {
                        struct_name: obj_name.to_string(),
                        field_name: fname.to_string(),
                        span: field.span.clone(),
                    });
                }

                // Validate field type
                if let Some(ty) = field.type_.as_ref() {
                    validate_struct_field_type(obj_name, field, ty)?;
                }
            }
        } else {
            // Like upstream, `force_align` on a table is ignored.
            // Validate default values fit in their type
            validate_default_value_ranges(obj)?;
        }

        // G3.4: Validate key attribute constraints (applies to both structs and tables)
        validate_key_attribute(obj)?;
    }

    Ok(())
}

fn invalid_field(obj: &schema::Object, field: &schema::Field, reason: String) -> AnalyzeError {
    AnalyzeError::InvalidField {
        field: format!(
            "{}.{}",
            obj.name.as_deref().unwrap_or(""),
            field.name.as_deref().unwrap_or("")
        ),
        reason,
        span: field.span.clone(),
    }
}

fn has_attribute(field: &schema::Field, name: &str) -> bool {
    field
        .attributes
        .as_ref()
        .is_some_and(|a| a.entries.iter().any(|e| e.key.as_deref() == Some(name)))
}

fn field_base_type(field: &schema::Field) -> BaseType {
    field
        .type_
        .as_ref()
        .and_then(|t| t.base_type)
        .unwrap_or(BaseType::BASE_TYPE_NONE)
}

/// Like upstream, a field may not have the name of a table or struct that is
/// visible where the field is declared.
fn validate_field_names(schema: &schema::Schema, index: &TypeIndex) -> Result<()> {
    for (obj_idx, obj) in schema.objects.iter().enumerate() {
        let namespace = obj.namespace.as_ref().and_then(|n| n.namespace.as_deref());
        for field in &obj.fields {
            let name = field.name.as_deref().unwrap_or("");
            if let Some(TypeRef::Object(_)) = index.resolve_declared(name, namespace, obj_idx) {
                let reason = "must not be the same as table or struct names".to_string();
                return Err(invalid_field(obj, field, reason));
            }
        }
    }
    Ok(())
}

/// Reject a field whose name is also generated for another field, such as
/// `items_length` next to the vector `items`.
fn validate_generated_name_clashes(obj: &schema::Object) -> Result<()> {
    const SUFFIXES: [(&str, BaseType); 5] = [
        ("Type", BaseType::BASE_TYPE_UNION),
        ("_length", BaseType::BASE_TYPE_VECTOR),
        ("Length", BaseType::BASE_TYPE_VECTOR),
        ("_byte_vector", BaseType::BASE_TYPE_STRING),
        ("ByteVector", BaseType::BASE_TYPE_STRING),
    ];
    let types: std::collections::HashMap<&str, BaseType> = obj
        .fields
        .iter()
        .map(|f| (f.name.as_deref().unwrap_or(""), field_base_type(f)))
        .collect();
    for field in &obj.fields {
        let name = field.name.as_deref().unwrap_or("");
        for (suffix, base_type) in SUFFIXES {
            let Some(other) = name.strip_suffix(suffix) else {
                continue;
            };
            if types.get(other) == Some(&base_type) {
                let reason = format!("clashes with code generated for field '{other}'");
                return Err(invalid_field(obj, field, reason));
            }
        }
    }
    Ok(())
}

/// Apply the attributes `vector64` and `offset64`. The first one also has a
/// 64-bit length.
fn apply_64_bit_offsets(schema: &mut schema::Schema) -> Result<()> {
    for obj in &mut schema.objects {
        for field_idx in 0..obj.fields.len() {
            let field = &obj.fields[field_idx];
            let has_long_length = has_attribute(field, "vector64");
            if !has_long_length && !has_attribute(field, "offset64") {
                continue;
            }
            let base_type = field_base_type(field);
            let is_vector = base_type == BaseType::BASE_TYPE_VECTOR;
            let fail = |reason: &str| Err(invalid_field(obj, field, reason.to_string()));
            if has_long_length && !is_vector {
                return fail("has the `vector64` attribute, which applies only to vectors");
            }
            if obj.is_struct || !(is_vector || base_type == BaseType::BASE_TYPE_STRING) {
                return fail(
                    "has the `offset64` attribute, which applies only to strings and vectors",
                );
            }
            let ty = field.type_.as_ref();
            let element = ty.and_then(|ty| ty.element_type);
            let is_plain_scalar = element.is_some_and(BaseType::is_scalar)
                && ty.is_some_and(|ty| ty.index.is_none_or(|index| index < 0));
            if is_vector && !is_plain_scalar && element != Some(BaseType::BASE_TYPE_STRUCT) {
                return fail("cannot have 64-bit offsets: only vectors of scalars are allowed to be 64-bit. (Structs count as scalars.)");
            }
            let field = &mut obj.fields[field_idx];
            field.is_offset_64 = true;
            if let Some(ty) = field.type_.as_mut().filter(|_| has_long_length) {
                ty.base_type = Some(BaseType::BASE_TYPE_VECTOR64);
                ty.base_size = Some(8);
            }
        }
    }
    Ok(())
}

/// A C++ type is held by a plain pointer unless the schema says otherwise.
/// The official compiler adds the attribute, which binary schemas show.
fn apply_default_cpp_pointers(schema: &mut schema::Schema) {
    let fields = schema.objects.iter_mut().flat_map(|obj| &mut obj.fields);
    for attributes in fields.filter_map(|field| field.attributes.as_mut()) {
        if attributes.has("cpp_type") && !attributes.has("cpp_ptr_type") {
            attributes.entries.push(schema::KeyValue {
                key: Some("cpp_ptr_type".to_string()),
                value: Some("naked".to_string()),
            });
        }
    }
}

fn validate_nested_flatbuffer(obj: &schema::Object, field: &schema::Field) -> Result<()> {
    let is_ubyte_vector = matches!(
        field_base_type(field),
        BaseType::BASE_TYPE_VECTOR | BaseType::BASE_TYPE_VECTOR64
    ) && field.type_.as_ref().is_some_and(|t| {
        t.element_type == Some(BaseType::BASE_TYPE_U_BYTE) && t.index.is_none_or(|i| i < 0)
    });
    if has_attribute(field, "nested_flatbuffer") && !is_ubyte_vector {
        let reason = "has `nested_flatbuffer`, which applies only to [ubyte]".to_string();
        return Err(invalid_field(obj, field, reason));
    }
    Ok(())
}

/// Attributes for generated C++ code that apply only to some fields.
fn validate_cpp_attributes(obj: &schema::Object, field: &schema::Field) -> Result<()> {
    let base_type = field_base_type(field);
    let element = field.type_.as_ref().and_then(|ty| ty.element_type);
    let is_inline = base_type == BaseType::BASE_TYPE_STRUCT
        || (base_type == BaseType::BASE_TYPE_VECTOR
            && matches!(
                element,
                Some(BaseType::BASE_TYPE_STRUCT | BaseType::BASE_TYPE_TABLE)
            ));
    let reason = if has_attribute(field, "shared") && base_type != BaseType::BASE_TYPE_STRING {
        "has `shared`, which applies only to strings"
    } else if has_attribute(field, "native_inline") && !is_inline {
        "has `native_inline`, which applies only to structs and vectors of structs or tables"
    } else if has_attribute(field, "cpp_type") && !has_attribute(field, "hash") {
        "has `cpp_type`, which needs `hash`"
    } else if has_attribute(field, "native_custom_alloc") {
        "has `native_custom_alloc`, which applies only to tables and structs"
    } else {
        return Ok(());
    };
    Err(invalid_field(obj, field, reason.to_string()))
}

/// The default of an enum field, 0 if there is none, must be one of its values.
///
/// Optional fields have no default, and a `bit_flags` value is a combination.
fn validate_enum_default(
    schema: &schema::Schema,
    obj: &schema::Object,
    field: &schema::Field,
) -> Result<()> {
    let Some(ty) = field.type_.as_ref() else {
        return Ok(());
    };
    let is_value = match ty.base_type {
        Some(BaseType::BASE_TYPE_ARRAY) => ty.element_type.is_some_and(|t| t.is_scalar()),
        Some(base_type) => base_type.is_scalar(),
        None => false,
    };
    let enum_def = ty
        .index
        .and_then(|i| usize::try_from(i).ok())
        .and_then(|i| schema.enums.get(i));
    let Some(enum_def) = enum_def.filter(|e| is_value && !e.is_union && !is_bit_flags(e)) else {
        return Ok(());
    };
    let default = field.default_integer.unwrap_or(0);
    if field.is_optional || enum_def.values.iter().any(|v| v.value == Some(default)) {
        return Ok(());
    }
    let enum_name = enum_def.name.as_deref().unwrap_or("");
    let reason = format!("has the default {default}, which is not part of enum '{enum_name}'");
    Err(invalid_field(obj, field, reason))
}

fn validate_union_discriminants(enum_def: &schema::Enum) -> Result<()> {
    let union_name = enum_def.name.as_deref().unwrap_or("");
    let base_type = enum_def.underlying_type.as_ref().and_then(|t| t.base_type);
    let has_ubyte_values = base_type.is_none_or(|bt| bt == BaseType::BASE_TYPE_U_TYPE);
    if !has_ubyte_values {
        validate_enum_underlying_type(enum_def)?;
        validate_enum_value_ranges(enum_def)?;
    }
    let mut seen = std::collections::HashSet::new();
    for variant in &enum_def.values {
        let value = variant.value.unwrap_or(0);
        if has_ubyte_values && u8::try_from(value).is_err() {
            return Err(AnalyzeError::EnumValueOutOfRange {
                enum_name: union_name.to_string(),
                value,
                type_name: "ubyte".to_string(),
                span: variant.span.clone(),
            });
        }
        if !seen.insert(value) {
            return Err(AnalyzeError::DuplicateEnumValue {
                enum_name: union_name.to_string(),
                value,
                span: variant.span.clone(),
            });
        }
    }
    Ok(())
}

fn validate_enum_underlying_type(enum_def: &schema::Enum) -> Result<()> {
    let enum_name = enum_def.name.as_deref().unwrap_or("");
    if let Some(ty) = enum_def.underlying_type.as_ref() {
        let bt = ty.base_type.unwrap_or(BaseType::BASE_TYPE_NONE);
        match bt {
            BaseType::BASE_TYPE_BYTE
            | BaseType::BASE_TYPE_U_BYTE
            | BaseType::BASE_TYPE_SHORT
            | BaseType::BASE_TYPE_U_SHORT
            | BaseType::BASE_TYPE_INT
            | BaseType::BASE_TYPE_U_INT
            | BaseType::BASE_TYPE_LONG
            | BaseType::BASE_TYPE_U_LONG => Ok(()),
            _ => Err(AnalyzeError::InvalidEnumUnderlyingType {
                enum_name: enum_name.to_string(),
                span: ty.span.clone(),
            }),
        }
    } else {
        Ok(())
    }
}

fn validate_enum_value_names(enum_def: &schema::Enum) -> Result<()> {
    let enum_name = enum_def.name.as_deref().unwrap_or("");
    let mut seen = std::collections::HashSet::new();
    for val in &enum_def.values {
        let name = val.name.as_deref().unwrap_or("");
        if !seen.insert(name) {
            return Err(AnalyzeError::DuplicateEnumValueName {
                enum_name: enum_name.to_string(),
                value_name: name.to_string(),
                span: val.span.clone(),
            });
        }
    }
    Ok(())
}

fn validate_duplicate_fields(obj: &schema::Object) -> Result<()> {
    let obj_name = obj.name.as_deref().unwrap_or("");
    let mut seen = std::collections::HashSet::new();
    for field in &obj.fields {
        let name = field.name.as_deref().unwrap_or("");
        if !seen.insert(name) {
            return Err(AnalyzeError::DuplicateFieldName {
                type_name: obj_name.to_string(),
                field_name: name.to_string(),
                span: field.span.clone(),
            });
        }
    }
    Ok(())
}

fn validate_force_align(obj: &schema::Object) -> Result<()> {
    let obj_name = obj.name.as_deref().unwrap_or("");
    if let Some(attrs) = obj.attributes.as_ref() {
        for entry in &attrs.entries {
            if entry.key.as_deref() == Some("force_align") {
                if let Some(ref val) = entry.value {
                    // G3.5: Report error on unparseable values instead of silently ignoring
                    match val.parse::<i64>() {
                        Ok(n) => {
                            if n <= 0 || (n & (n - 1)) != 0 {
                                return Err(AnalyzeError::ForceAlignNotPowerOf2 {
                                    name: obj_name.to_string(),
                                    value: n,
                                    span: obj.span.clone(),
                                });
                            }
                        }
                        Err(_) => {
                            return Err(AnalyzeError::InvalidForceAlignValue {
                                name: obj_name.to_string(),
                                value: val.clone(),
                                span: obj.span.clone(),
                            });
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

fn validate_enum_value_ranges(enum_def: &schema::Enum) -> Result<()> {
    let enum_name = enum_def.name.as_deref().unwrap_or("");
    let bt = enum_def
        .underlying_type
        .as_ref()
        .and_then(|t| t.base_type)
        .unwrap_or(BaseType::BASE_TYPE_NONE);

    let (min, max) = match bt {
        BaseType::BASE_TYPE_BYTE => (i8::MIN as i64, i8::MAX as i64),
        BaseType::BASE_TYPE_U_BYTE => (0i64, u8::MAX as i64),
        BaseType::BASE_TYPE_SHORT => (i16::MIN as i64, i16::MAX as i64),
        BaseType::BASE_TYPE_U_SHORT => (0i64, u16::MAX as i64),
        BaseType::BASE_TYPE_INT => (i32::MIN as i64, i32::MAX as i64),
        BaseType::BASE_TYPE_U_INT => (0i64, u32::MAX as i64),
        BaseType::BASE_TYPE_LONG => (i64::MIN, i64::MAX),
        // The parser has checked ulong values; they are stored by their bits.
        _ => return Ok(()),
    };

    let type_name = base_type_name(bt);

    for val in &enum_def.values {
        if let Some(v) = val.value {
            if v < min || v > max {
                return Err(AnalyzeError::EnumValueOutOfRange {
                    enum_name: enum_name.to_string(),
                    value: v,
                    type_name: type_name.to_string(),
                    span: val.span.clone(),
                });
            }
        }
    }
    Ok(())
}

/// Validate that bit_flags enum values are valid bit positions for the underlying type.
fn validate_bitflags_values(enum_def: &schema::Enum) -> Result<()> {
    let enum_name = enum_def.name.as_deref().unwrap_or("");
    let bt = enum_def
        .underlying_type
        .as_ref()
        .and_then(|t| t.base_type)
        .unwrap_or(BaseType::BASE_TYPE_NONE);

    // The highest bit of a signed type is its sign, not a flag.
    let max_bits: u32 = match bt {
        BaseType::BASE_TYPE_BYTE => 7,
        BaseType::BASE_TYPE_U_BYTE => 8,
        BaseType::BASE_TYPE_SHORT => 15,
        BaseType::BASE_TYPE_U_SHORT => 16,
        BaseType::BASE_TYPE_INT => 31,
        BaseType::BASE_TYPE_U_INT => 32,
        BaseType::BASE_TYPE_LONG => 63,
        BaseType::BASE_TYPE_U_LONG => 64,
        _ => return Ok(()),
    };

    let type_name = base_type_name(bt);

    for val in &enum_def.values {
        if let Some(v) = val.value {
            if v < 0 || v >= max_bits as i64 {
                return Err(AnalyzeError::BitFlagsValueOutOfRange {
                    enum_name: enum_name.to_string(),
                    value: v,
                    max_bits,
                    type_name: type_name.to_string(),
                });
            }
        }
    }
    Ok(())
}

fn base_type_name(bt: BaseType) -> &'static str {
    match bt {
        BaseType::BASE_TYPE_BYTE => "byte",
        BaseType::BASE_TYPE_U_BYTE => "ubyte",
        BaseType::BASE_TYPE_SHORT => "short",
        BaseType::BASE_TYPE_U_SHORT => "ushort",
        BaseType::BASE_TYPE_INT => "int",
        BaseType::BASE_TYPE_U_INT => "uint",
        BaseType::BASE_TYPE_LONG => "long",
        BaseType::BASE_TYPE_U_LONG => "ulong",
        BaseType::BASE_TYPE_FLOAT => "float",
        BaseType::BASE_TYPE_DOUBLE => "double",
        BaseType::BASE_TYPE_BOOL => "bool",
        BaseType::BASE_TYPE_STRING => "string",
        _ => "unknown",
    }
}

fn validate_default_value_ranges(obj: &schema::Object) -> Result<()> {
    let obj_name = obj.name.as_deref().unwrap_or("");

    for field in &obj.fields {
        let field_name = field.name.as_deref().unwrap_or("");
        let bt = field
            .type_
            .as_ref()
            .and_then(|t| t.base_type)
            .unwrap_or(BaseType::BASE_TYPE_NONE);

        // Only check integer defaults for scalar integer types
        if let Some(default_val) = field.default_integer {
            let range = match bt {
                BaseType::BASE_TYPE_BYTE => Some((i8::MIN as i64, i8::MAX as i64)),
                BaseType::BASE_TYPE_U_BYTE | BaseType::BASE_TYPE_BOOL => {
                    Some((0i64, u8::MAX as i64))
                }
                BaseType::BASE_TYPE_SHORT => Some((i16::MIN as i64, i16::MAX as i64)),
                BaseType::BASE_TYPE_U_SHORT => Some((0i64, u16::MAX as i64)),
                BaseType::BASE_TYPE_INT => Some((i32::MIN as i64, i32::MAX as i64)),
                BaseType::BASE_TYPE_U_INT => Some((0i64, u32::MAX as i64)),
                BaseType::BASE_TYPE_LONG => Some((i64::MIN, i64::MAX)),
                // The parser reads the default of an enum field before it knows
                // the type, so a negative literal gets this far.
                BaseType::BASE_TYPE_U_LONG
                    if field.type_.as_ref().is_some_and(|t| t.index.is_some())
                        && field.default_string.is_none() =>
                {
                    Some((0i64, i64::MAX))
                }
                // Otherwise a ulong is stored by its bits and already checked.
                _ => None,
            };

            if let Some((min, max)) = range {
                if default_val < min || default_val > max {
                    return Err(AnalyzeError::DefaultValueOutOfRange {
                        table_name: obj_name.to_string(),
                        field_name: field_name.to_string(),
                        value: default_val,
                        type_name: base_type_name(bt).to_string(),
                        span: field.span.clone(),
                    });
                }
            }
        }
    }
    Ok(())
}

const ONLY_FIXED_TYPES: &str = "structs may contain only scalar or struct fields";

fn validate_struct_field_type(
    struct_name: &str,
    field: &schema::Field,
    ty: &schema::Type,
) -> Result<()> {
    let bt = ty.base_type.unwrap_or(BaseType::BASE_TYPE_NONE);

    match bt {
        // Allowed in structs: scalars, other structs
        BaseType::BASE_TYPE_BOOL
        | BaseType::BASE_TYPE_BYTE
        | BaseType::BASE_TYPE_U_BYTE
        | BaseType::BASE_TYPE_SHORT
        | BaseType::BASE_TYPE_U_SHORT
        | BaseType::BASE_TYPE_INT
        | BaseType::BASE_TYPE_U_INT
        | BaseType::BASE_TYPE_LONG
        | BaseType::BASE_TYPE_U_LONG
        | BaseType::BASE_TYPE_FLOAT
        | BaseType::BASE_TYPE_DOUBLE
        | BaseType::BASE_TYPE_STRUCT => Ok(()),

        // Fixed arrays: allowed, but element type must also be struct-safe
        BaseType::BASE_TYPE_ARRAY => {
            let et = ty.element_type.unwrap_or(BaseType::BASE_TYPE_NONE);
            match et {
                BaseType::BASE_TYPE_BOOL
                | BaseType::BASE_TYPE_BYTE
                | BaseType::BASE_TYPE_U_BYTE
                | BaseType::BASE_TYPE_SHORT
                | BaseType::BASE_TYPE_U_SHORT
                | BaseType::BASE_TYPE_INT
                | BaseType::BASE_TYPE_U_INT
                | BaseType::BASE_TYPE_LONG
                | BaseType::BASE_TYPE_U_LONG
                | BaseType::BASE_TYPE_FLOAT
                | BaseType::BASE_TYPE_DOUBLE
                | BaseType::BASE_TYPE_STRUCT => Ok(()),
                _ => Err(AnalyzeError::InvalidStructField {
                    struct_name: struct_name.to_string(),
                    field_name: field.name.as_deref().unwrap_or("").to_string(),
                    reason: ONLY_FIXED_TYPES.to_string(),
                    span: field.span.clone(),
                }),
            }
        }

        // Not allowed: tables, strings, vectors, unions
        _ => Err(AnalyzeError::InvalidStructField {
            struct_name: struct_name.to_string(),
            field_name: field.name.as_deref().unwrap_or("").to_string(),
            reason: ONLY_FIXED_TYPES.to_string(),
            span: field.span.clone(),
        }),
    }
}

/// G3.3: Validate union NONE variant position and value.
/// NONE must be the first variant (index 0) and have value 0.
fn validate_union_none_variant(enum_def: &schema::Enum) -> Result<()> {
    let union_name = enum_def.name.as_deref().unwrap_or("");

    for (idx, val) in enum_def.values.iter().enumerate() {
        if val.name.as_deref() == Some("NONE") {
            if idx != 0 {
                return Err(AnalyzeError::InvalidUnionNone {
                    union_name: union_name.to_string(),
                    reason: "must be the first variant (index 0)".to_string(),
                    span: val.span.clone(),
                });
            }
            if let Some(v) = val.value {
                if v != 0 {
                    return Err(AnalyzeError::InvalidUnionNone {
                        union_name: union_name.to_string(),
                        reason: format!("must have value 0, got {v}"),
                        span: val.span.clone(),
                    });
                }
            }
        }
    }
    Ok(())
}

/// G3.4: Validate key attribute constraints.
/// - At most one key field per table/struct
/// - Key field must be scalar, string, struct or an array of scalars or structs
///   (not table, vector, union, etc.)
/// - Key field cannot be deprecated
fn validate_key_attribute(obj: &schema::Object) -> Result<()> {
    let obj_name = obj.name.as_deref().unwrap_or("");
    let mut first_key: Option<&str> = None;

    for field in &obj.fields {
        if !field.is_key {
            continue;
        }
        let fname = field.name.as_deref().unwrap_or("");

        // Check for multiple keys
        if let Some(existing) = first_key {
            return Err(AnalyzeError::MultipleKeys {
                table_name: obj_name.to_string(),
                field_a: existing.to_string(),
                field_b: fname.to_string(),
                span: field.span.clone(),
            });
        }
        first_key = Some(fname);

        // Key field must be a scalar, a string, a struct or an array of them
        if let Some(ty) = field.type_.as_ref() {
            let bt = ty.base_type.unwrap_or(BaseType::BASE_TYPE_NONE);
            let single = if bt == BaseType::BASE_TYPE_ARRAY {
                ty.element_type.unwrap_or(BaseType::BASE_TYPE_NONE)
            } else {
                bt
            };
            match single {
                BaseType::BASE_TYPE_STRUCT
                | BaseType::BASE_TYPE_BOOL
                | BaseType::BASE_TYPE_BYTE
                | BaseType::BASE_TYPE_U_BYTE
                | BaseType::BASE_TYPE_SHORT
                | BaseType::BASE_TYPE_U_SHORT
                | BaseType::BASE_TYPE_INT
                | BaseType::BASE_TYPE_U_INT
                | BaseType::BASE_TYPE_LONG
                | BaseType::BASE_TYPE_U_LONG
                | BaseType::BASE_TYPE_FLOAT
                | BaseType::BASE_TYPE_DOUBLE
                | BaseType::BASE_TYPE_STRING => {}
                _ => {
                    return Err(AnalyzeError::InvalidKeyFieldType {
                        table_name: obj_name.to_string(),
                        field_name: fname.to_string(),
                        actual_type: format!("{:?}", bt),
                        span: field.span.clone(),
                    });
                }
            }
        }

        // Key field cannot be deprecated
        if field.is_deprecated {
            return Err(AnalyzeError::DeprecatedKeyField {
                table_name: obj_name.to_string(),
                field_name: fname.to_string(),
                span: field.span.clone(),
            });
        }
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
