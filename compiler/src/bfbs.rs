//! Serialize and deserialize compiled Schemas to/from the binary FlatBuffers schema
//! format (.bfbs).
//!
//! The .bfbs format is defined by `reflection.fbs` and uses the file identifier "BFBS".
//! `bfbs_writer.rs` has the serialization. Deserialization uses the generated
//! reflection reader types.
//!
//! ## TABLE vs STRUCT Disambiguation (Deserialization)
//!
//! The wire format uses a single `Obj` (byte value 15) for both TABLE and STRUCT
//! base types. During deserialization, all `Obj` bytes are initially read as
//! `BASE_TYPE_TABLE`. A post-pass then checks each `Type.index` against the
//! `is_struct` flag on the referenced object and corrects it to `BASE_TYPE_STRUCT`
//! where needed.

use std::path::Path;

use crate::schema;
use crate::schema::resolved::ResolvedSchema;

use crate::bfbs_writer;
pub use crate::bfbs_writer::BfbsOptions;
use crate::flat_builder::BuilderError;
use crate::reflection::reflection as refl;

// ---------------------------------------------------------------------------
// Error type
// ---------------------------------------------------------------------------

/// Errors that can occur during BFBS serialization or deserialization.
#[derive(Debug, thiserror::Error)]
pub enum BfbsError {
    #[error("invalid resolved schema: {0}")]
    Schema(#[from] schema::resolved::ResolveError),

    #[error("cannot build the BFBS buffer: {0}")]
    Build(#[from] BuilderError),

    #[error("invalid BFBS buffer: {0}")]
    Invalid(String),

    #[error("unknown base type byte: {0}")]
    UnknownBaseType(u8),

    #[error("unresolved BFBS reference at {context}: '{target}'")]
    UnresolvedReference { context: String, target: String },
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Prepare the source file names in a schema for a `.bfbs` file, as `flatc`
/// does: relative to `project_root`, such as `//dir/file.fbs`, or absolute.
/// Without a project root they are left out, so that no path of the machine
/// ends up in the file.
pub fn set_project_root(
    schema: &mut ResolvedSchema,
    project_root: Option<&Path>,
    absolute_paths: bool,
) {
    let rename = |file: &str| -> Option<String> {
        let root = project_root?;
        if absolute_paths {
            return Some(file.to_string());
        }
        Some(relative_to_root(root, Path::new(file)))
    };
    let objects = schema.objects.iter_mut().map(|o| &mut o.declaration_file);
    let enums = schema.enums.iter_mut().map(|e| &mut e.declaration_file);
    let services = schema.services.iter_mut().map(|s| &mut s.declaration_file);
    for file in objects.chain(enums).chain(services) {
        *file = file.as_deref().and_then(rename);
    }
    if project_root.is_none() {
        schema.fbs_files.clear();
    }
    schema.fbs_files.sort_by(|a, b| a.filename.cmp(&b.filename));
    for file in &mut schema.fbs_files {
        file.filename = file.filename.as_deref().and_then(rename);
        file.included_filenames = file
            .included_filenames
            .iter()
            .filter_map(|name| rename(name))
            .collect();
    }
}

/// `//` and the path from `root` to `file`, with `/` between directories.
fn relative_to_root(root: &Path, file: &Path) -> String {
    let common = root
        .components()
        .zip(file.components())
        .take_while(|(a, b)| a == b)
        .count();
    let up = std::iter::repeat_n("..".to_string(), root.components().count() - common);
    let down = file
        .components()
        .skip(common)
        .map(|part| part.as_os_str().to_string_lossy().to_string());
    format!("//{}", up.chain(down).collect::<Vec<_>>().join("/"))
}

/// Serialize a compiled Schema into the .bfbs binary format, with its doc
/// comments and all of its attributes.
///
/// The output is a valid FlatBuffer with file identifier "BFBS" conforming to
/// the official `reflection.fbs` schema.
pub fn serialize_schema(schema: &ResolvedSchema) -> Result<Vec<u8>, BfbsError> {
    let options = BfbsOptions {
        comments: true,
        builtins: true,
    };
    serialize_schema_with_options(schema, options)
}

/// Like [`serialize_schema`], with only what the options ask for.
pub fn serialize_schema_with_options(
    schema: &ResolvedSchema,
    options: BfbsOptions,
) -> Result<Vec<u8>, BfbsError> {
    schema.validate()?;
    Ok(bfbs_writer::write(schema, options)?)
}

// ---------------------------------------------------------------------------
// Legacy helpers (used by deserialization which builds parsed Schema types)
// ---------------------------------------------------------------------------

fn namespace_and_name(obj: &schema::Object) -> (&str, &str) {
    let namespace = obj
        .namespace
        .as_ref()
        .and_then(|ns| ns.namespace.as_deref());
    (namespace.unwrap_or(""), obj.name.as_deref().unwrap_or(""))
}

fn fully_qualified_obj_name(obj: &schema::Object) -> String {
    match namespace_and_name(obj) {
        ("", name) => name.to_string(),
        (namespace, name) => [namespace, ".", name].concat(),
    }
}

/// Whether `full_name` is the [`fully_qualified_obj_name`] of `obj`.
fn has_full_name(obj: &schema::Object, full_name: &str) -> bool {
    match namespace_and_name(obj) {
        ("", name) => full_name == name,
        (namespace, name) => {
            full_name
                .strip_suffix(name)
                .and_then(|rest| rest.strip_suffix('.'))
                == Some(namespace)
        }
    }
}

// ---------------------------------------------------------------------------
// Deserialization: .bfbs -> Schema
// ---------------------------------------------------------------------------

/// Deserialize a .bfbs binary buffer into an owned, validated `ResolvedSchema`.
///
/// The buffer must be a valid FlatBuffer with the "BFBS" file identifier.
/// After initial conversion, a post-pass disambiguates TABLE vs STRUCT references
/// using the `is_struct` flag on each object.
pub fn deserialize_resolved_schema(buf: &[u8]) -> Result<ResolvedSchema, BfbsError> {
    if buf.len() < 8 {
        return Err(BfbsError::Invalid("buffer too small".into()));
    }

    // Verify file identifier
    if !refl::schema_buffer_has_identifier(buf) {
        return Err(BfbsError::Invalid("missing BFBS file identifier".into()));
    }

    let root = refl::root_as_schema(buf)
        .map_err(|e| BfbsError::Invalid(format!("flatbuffer verification failed: {e}")))?;

    // Build object struct-ness lookup (indexed by position in the objects vector).
    let objects_vec = root.objects();
    let mut is_struct_flags: Vec<bool> = Vec::with_capacity(objects_vec.len());
    for i in 0..objects_vec.len() {
        is_struct_flags.push(objects_vec.get(i).is_struct());
    }

    // Convert objects
    let mut out_objects: Vec<schema::Object> = Vec::with_capacity(objects_vec.len());
    for i in 0..objects_vec.len() {
        out_objects.push(read_object(&objects_vec.get(i), &is_struct_flags)?);
    }

    // Convert enums
    let enums_vec = root.enums();
    let mut out_enums: Vec<schema::Enum> = Vec::with_capacity(enums_vec.len());
    for i in 0..enums_vec.len() {
        out_enums.push(read_enum(&enums_vec.get(i), &is_struct_flags)?);
    }

    restore_union_types(&mut out_objects, &out_enums);

    // Convert services
    let mut out_services: Vec<schema::Service> = Vec::new();
    if let Some(svcs) = root.services() {
        for i in 0..svcs.len() {
            out_services.push(read_service(&svcs.get(i), &is_struct_flags)?);
        }
    }

    // Resolve RPC request/response indices by matching inline Object names
    // against the deserialized objects list.
    resolve_rpc_indices(&mut out_services, &out_objects)?;

    // Convert fbs_files
    let mut out_fbs_files: Vec<schema::SchemaFile> = Vec::new();
    if let Some(files) = root.fbs_files() {
        for i in 0..files.len() {
            out_fbs_files.push(read_schema_file(&files.get(i)));
        }
    }

    // root_table: find by name in out_objects, and record the index
    let (root_table, root_table_index) = match root.root_table() {
        Some(rt) => {
            let rt_name = rt.name();
            let mut objects = out_objects.iter().enumerate();
            let found = objects.find(|(_, obj)| has_full_name(obj, rt_name));
            match found {
                Some((idx, obj)) => (Some(obj.clone()), Some(idx)),
                None => {
                    return Err(BfbsError::UnresolvedReference {
                        context: "schema.root_table".to_string(),
                        target: rt_name.to_string(),
                    });
                }
            }
        }
        None => (None, None),
    };

    let advanced_features = schema::AdvancedFeatures(root.advanced_features().bits());

    let parsed = schema::Schema {
        objects: out_objects,
        enums: out_enums,
        file_ident: read_name(root.file_ident()),
        file_ext: read_name(root.file_ext()),
        root_table,
        root_table_index,
        services: out_services,
        advanced_features,
        fbs_files: out_fbs_files,
        declared_attributes: Vec::new(),
    };
    ResolvedSchema::try_from(parsed).map_err(BfbsError::Schema)
}

/// Deserialize a .bfbs buffer into the legacy parsed schema representation.
///
/// This compatibility API uses the strict resolved path and therefore never
/// returns partial root or RPC references.
pub fn deserialize_schema(buf: &[u8]) -> Result<schema::Schema, BfbsError> {
    let resolved = deserialize_resolved_schema(buf)?;
    let mut legacy = resolved.as_legacy()?;
    for (legacy_service, resolved_service) in legacy.services.iter_mut().zip(&resolved.services) {
        for (legacy_call, resolved_call) in
            legacy_service.calls.iter_mut().zip(&resolved_service.calls)
        {
            legacy_call.request = Some(legacy.objects[resolved_call.request_index].clone());
            legacy_call.response = Some(legacy.objects[resolved_call.response_index].clone());
        }
    }
    Ok(legacy)
}

/// Resolve `request_index` and `response_index` on RpcCalls by matching
/// the inline Object's fully-qualified name against the objects list.
fn resolve_rpc_indices(
    services: &mut [schema::Service],
    objects: &[schema::Object],
) -> Result<(), BfbsError> {
    for service in services.iter_mut() {
        let service_name = service.name.as_deref().unwrap_or("<unnamed>");
        for call in service.calls.iter_mut() {
            let call_name = call.name.as_deref().unwrap_or("<unnamed>");
            if let Some(ref req) = call.request {
                let fq = fully_qualified_obj_name(req);
                let idx = objects
                    .iter()
                    .position(|o| has_full_name(o, &fq))
                    .ok_or_else(|| BfbsError::UnresolvedReference {
                        context: format!("service '{service_name}' call '{call_name}' request"),
                        target: fq,
                    })?;
                call.request_index = Some(i32::try_from(idx).map_err(|_| {
                    BfbsError::Invalid(format!(
                        "service '{service_name}' call '{call_name}' request index exceeds i32"
                    ))
                })?);
            }
            if let Some(ref resp) = call.response {
                let fq = fully_qualified_obj_name(resp);
                let idx = objects
                    .iter()
                    .position(|o| has_full_name(o, &fq))
                    .ok_or_else(|| BfbsError::UnresolvedReference {
                        context: format!("service '{service_name}' call '{call_name}' response"),
                        target: fq,
                    })?;
                call.response_index = Some(i32::try_from(idx).map_err(|_| {
                    BfbsError::Invalid(format!(
                        "service '{service_name}' call '{call_name}' response index exceeds i32"
                    ))
                })?);
            }
        }
    }
    Ok(())
}

/// The type field of a union is a `UType` in a `.bfbs`, but has the underlying
/// type of the union in a schema.
fn restore_union_types(objects: &mut [schema::Object], enums: &[schema::Enum]) {
    let is_union_type =
        |ty: Option<schema::BaseType>| ty == Some(schema::BaseType::BASE_TYPE_U_TYPE);
    let fields = objects.iter_mut().flat_map(|object| &mut object.fields);
    for ty in fields.filter_map(|field| field.type_.as_mut()) {
        let index = ty.index.and_then(|index| usize::try_from(index).ok());
        let enum_def = index.and_then(|index| enums.get(index));
        let underlying = enum_def.and_then(|enum_def| enum_def.underlying_type.as_ref());
        let Some(underlying) = underlying.and_then(|underlying| underlying.base_type) else {
            continue;
        };
        let underlying = underlying.of_union_type_field();
        let size = underlying.scalar_byte_size() as u32;
        if is_union_type(ty.base_type) {
            ty.base_type = Some(underlying);
            ty.base_size = Some(size);
        } else if is_union_type(ty.element_type) {
            ty.element_type = Some(underlying);
            ty.element_size = Some(size);
        }
    }
}

/// `flatc` writes an empty string for a name that is not set.
fn read_name(name: Option<&str>) -> Option<String> {
    name.filter(|name| !name.is_empty()).map(str::to_string)
}

/// Split a fully-qualified name like "MyGame.Example.Monster" into
/// (Some("MyGame.Example"), "Monster"). If there is no dot, returns (None, name).
fn split_fq_name(fq: &str) -> (Option<&str>, &str) {
    match fq.rfind('.') {
        Some(pos) => (Some(&fq[..pos]), &fq[pos + 1..]),
        None => (None, fq),
    }
}

fn read_base_type(
    b: u8,
    is_struct_flags: &[bool],
    index: i32,
) -> Result<schema::BaseType, BfbsError> {
    let bt = schema::BaseType::from_reflection_byte(b).ok_or(BfbsError::UnknownBaseType(b))?;

    // Disambiguate Obj (15) -> TABLE or STRUCT based on the referenced object
    if bt == schema::BaseType::BASE_TYPE_TABLE
        && index >= 0
        && (index as usize) < is_struct_flags.len()
        && is_struct_flags[index as usize]
    {
        return Ok(schema::BaseType::BASE_TYPE_STRUCT);
    }
    Ok(bt)
}

fn read_type(ty: &refl::Type<'_>, is_struct_flags: &[bool]) -> Result<schema::Type, BfbsError> {
    let index = ty.index();
    let base_type = read_base_type(ty.base_type().0 as u8, is_struct_flags, index)?;
    let element_byte = ty.element().0 as u8;
    let element_type = if element_byte != 0 {
        Some(read_base_type(element_byte, is_struct_flags, index)?)
    } else {
        None
    };

    let fixed_length = ty.fixed_length();
    let base_size = ty.base_size();
    let element_size = ty.element_size();

    Ok(schema::Type {
        base_type: Some(base_type),
        base_size: Some(base_size),
        element_size: if element_size != 0 {
            Some(element_size)
        } else {
            None
        },
        element_type,
        index: if index != -1 { Some(index) } else { None },
        fixed_length: if fixed_length != 0 {
            Some(fixed_length as u32)
        } else {
            None
        },
        unresolved_name: None,
        span: None,
    })
}

fn read_key_value(kv: &refl::KeyValue<'_>) -> schema::KeyValue {
    schema::KeyValue {
        key: Some(kv.key().to_string()),
        value: kv.value().map(|s| s.to_string()),
    }
}

fn read_attributes(
    attrs: Option<flatbuffers::Vector<'_, flatbuffers::ForwardsUOffset<refl::KeyValue<'_>>>>,
) -> Option<schema::Attributes> {
    let vec = attrs?;
    if vec.is_empty() {
        return None;
    }
    let entries: Vec<schema::KeyValue> = (0..vec.len())
        .map(|i| read_key_value(&vec.get(i)))
        .collect();
    Some(schema::Attributes { entries })
}

fn read_documentation(
    doc: Option<flatbuffers::Vector<'_, flatbuffers::ForwardsUOffset<&str>>>,
) -> Option<schema::Documentation> {
    let vec = doc?;
    if vec.is_empty() {
        return None;
    }
    let lines: Vec<String> = (0..vec.len()).map(|i| vec.get(i).to_string()).collect();
    Some(schema::Documentation { lines })
}

fn read_field(
    field: &refl::Field<'_>,
    is_struct_flags: &[bool],
    parent_is_struct: bool,
) -> Result<schema::Field, BfbsError> {
    let ty = read_type(&field.type_(), is_struct_flags)?;
    let id = field.id();
    let offset = field.offset();
    let default_integer = field.default_integer();
    let default_real = field.default_real();
    let is_scalar = ty.base_type.is_some_and(|base_type| base_type.is_scalar());

    Ok(schema::Field {
        name: Some(field.name().to_string()),
        unresolved_default: None,
        type_: Some(ty),
        id: Some(id as u32),
        offset: if parent_is_struct || offset != 0 {
            Some(offset as u32)
        } else {
            None
        },
        default_integer: if default_integer != 0 {
            Some(default_integer)
        } else {
            None
        },
        default_real: if default_real != 0.0 {
            Some(default_real)
        } else {
            None
        },
        default_string: None,
        default_float_text: None,
        is_deprecated: field.deprecated(),
        is_required: field.required(),
        is_key: field.key(),
        // Only optional scalars are marked in a resolved schema.
        is_optional: field.optional() && is_scalar,
        attributes: read_attributes(field.attributes()),
        documentation: read_documentation(field.documentation()),
        padding: if field.padding() != 0 {
            Some(field.padding() as u32)
        } else {
            None
        },
        is_offset_64: field.offset64(),
        nested_table: None,
        span: None,
    })
}

fn read_object(
    obj: &refl::Object<'_>,
    is_struct_flags: &[bool],
) -> Result<schema::Object, BfbsError> {
    let fq_name = obj.name();
    let (ns, short_name) = split_fq_name(fq_name);

    let fields_vec = obj.fields();
    let mut fields: Vec<schema::Field> = Vec::with_capacity(fields_vec.len());
    for i in 0..fields_vec.len() {
        fields.push(read_field(
            &fields_vec.get(i),
            is_struct_flags,
            obj.is_struct(),
        )?);
    }
    // Sort fields by id to restore original declaration order
    fields.sort_by_key(|f| f.id.unwrap_or(0));
    if let Some(id) = fields.last().and_then(|field| field.id) {
        if id as usize >= fields.len() {
            return Err(BfbsError::Invalid(format!(
                "field id {id} of '{fq_name}' exceeds the field count {}",
                fields.len()
            )));
        }
    }

    let minalign = obj.minalign();
    let bytesize = obj.bytesize();

    Ok(schema::Object {
        name: Some(short_name.to_string()),
        fields,
        is_struct: obj.is_struct(),
        min_align: if minalign != 0 { Some(minalign) } else { None },
        byte_size: if bytesize != 0 { Some(bytesize) } else { None },
        attributes: read_attributes(obj.attributes()),
        documentation: read_documentation(obj.documentation()),
        declaration_file: read_name(obj.declaration_file()),
        namespace: ns.map(|s| schema::Namespace {
            namespace: Some(s.to_string()),
        }),
        span: None,
    })
}

fn read_enum_val(
    ev: &refl::EnumVal<'_>,
    is_struct_flags: &[bool],
    is_union: bool,
) -> Result<schema::EnumVal, BfbsError> {
    let union_type = match (is_union, ev.union_type()) {
        (true, Some(ut)) => {
            let ty = read_type(&ut, is_struct_flags)?;
            (ty.base_type != Some(schema::BaseType::BASE_TYPE_NONE)).then_some(ty)
        }
        _ => None,
    };

    Ok(schema::EnumVal {
        name: Some(ev.name().to_string()),
        value: Some(ev.value()),
        unresolved_value: None,
        union_type,
        documentation: read_documentation(ev.documentation()),
        attributes: read_attributes(ev.attributes()),
        span: None,
    })
}

fn read_enum(e: &refl::Enum<'_>, is_struct_flags: &[bool]) -> Result<schema::Enum, BfbsError> {
    let fq_name = e.name();
    let (ns, short_name) = split_fq_name(fq_name);

    let values_vec = e.values();
    let mut values: Vec<schema::EnumVal> = Vec::with_capacity(values_vec.len());
    for i in 0..values_vec.len() {
        values.push(read_enum_val(
            &values_vec.get(i),
            is_struct_flags,
            e.is_union(),
        )?);
    }

    let underlying = read_type(&e.underlying_type(), is_struct_flags)?;

    Ok(schema::Enum {
        name: Some(short_name.to_string()),
        values,
        is_union: e.is_union(),
        underlying_type: Some(underlying),
        attributes: read_attributes(e.attributes()),
        documentation: read_documentation(e.documentation()),
        declaration_file: read_name(e.declaration_file()),
        namespace: ns.map(|s| schema::Namespace {
            namespace: Some(s.to_string()),
        }),
        span: None,
    })
}

fn read_service(
    svc: &refl::Service<'_>,
    is_struct_flags: &[bool],
) -> Result<schema::Service, BfbsError> {
    let fq_name = svc.name();
    let (ns, short_name) = split_fq_name(fq_name);

    let mut calls: Vec<schema::RpcCall> = Vec::new();
    if let Some(calls_vec) = svc.calls() {
        for i in 0..calls_vec.len() {
            calls.push(read_rpc_call(&calls_vec.get(i), is_struct_flags)?);
        }
    }

    Ok(schema::Service {
        name: Some(short_name.to_string()),
        calls,
        attributes: read_attributes(svc.attributes()),
        documentation: read_documentation(svc.documentation()),
        declaration_file: read_name(svc.declaration_file()),
        namespace: ns.map(|s| schema::Namespace {
            namespace: Some(s.to_string()),
        }),
        span: None,
    })
}

fn read_rpc_call(
    call: &refl::RPCCall<'_>,
    is_struct_flags: &[bool],
) -> Result<schema::RpcCall, BfbsError> {
    // Read inline Objects to extract names; indices are resolved in a post-pass.
    let request = read_object(&call.request(), is_struct_flags)?;
    let response = read_object(&call.response(), is_struct_flags)?;
    Ok(schema::RpcCall {
        name: Some(call.name().to_string()),
        request_index: None, // resolved in resolve_rpc_indices()
        response_index: None,
        request: Some(request),
        response: Some(response),
        attributes: read_attributes(call.attributes()),
        documentation: read_documentation(call.documentation()),
        span: None,
    })
}

fn read_schema_file(sf: &refl::SchemaFile<'_>) -> schema::SchemaFile {
    let included = match sf.included_filenames() {
        Some(vec) => (0..vec.len()).map(|i| vec.get(i).to_string()).collect(),
        None => Vec::new(),
    };

    schema::SchemaFile {
        filename: Some(sf.filename().to_string()),
        included_filenames: included,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::resolved::{ResolvedField, ResolvedObject, ResolvedType};

    fn compile_to_bfbs(source: &str) -> Vec<u8> {
        let schema = crate::compile_single(source)
            .expect("compile BFBS fixture")
            .schema;
        serialize_schema(&schema).expect("serialize BFBS fixture")
    }

    fn table_field_location(
        buf: &[u8],
        table_location: usize,
        slot: flatbuffers::VOffsetT,
    ) -> Option<usize> {
        let soff = i32::from_le_bytes(
            buf.get(table_location..table_location + 4)?
                .try_into()
                .ok()?,
        );
        let vtable_location = if soff >= 0 {
            table_location.checked_sub(soff as usize)?
        } else {
            table_location.checked_add(soff.unsigned_abs() as usize)?
        };
        let vtable_length = u16::from_le_bytes(
            buf.get(vtable_location..vtable_location + 2)?
                .try_into()
                .ok()?,
        );
        if slot >= vtable_length {
            return None;
        }
        let field_offset = u16::from_le_bytes(
            buf.get(vtable_location + slot as usize..vtable_location + slot as usize + 2)?
                .try_into()
                .ok()?,
        ) as usize;
        (field_offset != 0).then(|| table_location + field_offset)
    }

    fn set_first_field_type_index(buf: &mut [u8], object_name: &str, index: i32) {
        let root = refl::root_as_schema(buf).expect("verified BFBS fixture");
        let objects = root.objects();
        let object = (0..objects.len())
            .map(|position| objects.get(position))
            .find(|object| object.name() == object_name)
            .expect("fixture object");
        let type_location = object.fields().get(0).type_()._tab.loc();
        let index_location = table_field_location(buf, type_location, refl::Type::VT_INDEX)
            .expect("serialized type index");
        buf[index_location..index_location + 4].copy_from_slice(&index.to_le_bytes());
    }

    #[test]
    fn a_field_id_above_the_field_count_is_an_error() {
        // Arrange
        let mut buf = compile_to_bfbs("table T { a:int; b:int; } root_type T;");
        let root = refl::root_as_schema(&buf).expect("verified BFBS fixture");
        let field = root.objects().get(0).fields().get(1)._tab.loc();
        let id = table_field_location(&buf, field, refl::Field::VT_ID).expect("serialized id");
        buf[id..id + 2].copy_from_slice(&2u16.to_le_bytes());

        // Act
        let result = deserialize_resolved_schema(&buf);

        // Assert
        let error = result.unwrap_err().to_string();
        assert!(error.contains("field id 2 of 'T' exceeds"), "{error}");
    }

    #[test]
    fn test_serialize_empty_schema() {
        let schema = ResolvedSchema {
            objects: vec![],
            enums: vec![],
            file_ident: None,
            file_ext: None,
            root_table_index: None,
            services: vec![],
            advanced_features: schema::AdvancedFeatures(0),
            fbs_files: vec![],
            declared_attributes: Vec::new(),
        };
        let buf = serialize_schema(&schema).expect("serialize schema");
        assert!(buf.len() >= 8, "buffer too small: {} bytes", buf.len());
        assert_eq!(&buf[4..8], b"BFBS", "missing BFBS file identifier");
    }

    #[test]
    fn test_serialize_minimal_schema_with_table() {
        let obj = ResolvedObject {
            name: "Monster".to_string(),
            fields: vec![ResolvedField {
                name: "hp".to_string(),
                type_: ResolvedType {
                    base_type: schema::BaseType::BASE_TYPE_SHORT,
                    base_size: Some(2),
                    element_size: None,
                    element_type: None,
                    index: None,
                    fixed_length: None,
                },
                id: Some(0),
                offset: None,
                default_integer: None,
                default_real: None,
                default_string: None,
                default_float_text: None,
                is_deprecated: false,
                is_required: false,
                is_key: false,
                is_optional: false,
                attributes: None,
                documentation: None,
                padding: None,
                is_offset_64: false,
                nested_table: None,
                span: None,
            }],
            is_struct: false,
            min_align: None,
            byte_size: None,
            attributes: None,
            documentation: None,
            declaration_file: None,
            namespace: None,
            span: None,
        };

        let schema = ResolvedSchema {
            objects: vec![obj],
            enums: vec![],
            file_ident: None,
            file_ext: None,
            root_table_index: Some(0),
            services: vec![],
            advanced_features: schema::AdvancedFeatures(0),
            fbs_files: vec![],
            declared_attributes: Vec::new(),
        };

        let buf = serialize_schema(&schema).expect("serialize schema");
        assert_eq!(&buf[4..8], b"BFBS");
        assert!(buf.len() > 20, "buffer suspiciously small");
    }

    #[test]
    fn test_base_type_reflection_byte() {
        assert_eq!(schema::BaseType::BASE_TYPE_NONE.to_reflection_byte(), 0);
        assert_eq!(schema::BaseType::BASE_TYPE_BOOL.to_reflection_byte(), 2);
        assert_eq!(schema::BaseType::BASE_TYPE_TABLE.to_reflection_byte(), 15);
        assert_eq!(schema::BaseType::BASE_TYPE_STRUCT.to_reflection_byte(), 15);
        assert_eq!(schema::BaseType::BASE_TYPE_UNION.to_reflection_byte(), 16);
        assert_eq!(
            schema::BaseType::BASE_TYPE_VECTOR64.to_reflection_byte(),
            18
        );
    }

    #[test]
    fn strict_deserializer_rejects_root_missing_from_objects() {
        // Arrange
        let mut buf = compile_to_bfbs("table RootA {} root_type RootA;");
        let root = refl::root_as_schema(&buf).expect("verified BFBS fixture");
        let objects_field = table_field_location(&buf, root._tab.loc(), refl::Schema::VT_OBJECTS)
            .expect("objects field");
        let objects_location = objects_field
            + u32::from_le_bytes(buf[objects_field..objects_field + 4].try_into().unwrap())
                as usize;
        buf[objects_location..objects_location + 4].copy_from_slice(&0_u32.to_le_bytes());

        // Act
        let error = deserialize_resolved_schema(&buf).unwrap_err();

        // Assert
        assert!(error.to_string().contains("schema.root_table"));
        assert!(error.to_string().contains("RootA"));
    }

    #[test]
    fn strict_deserializer_rejects_missing_rpc_request_and_response() {
        // Arrange
        let source =
            "table Request {} table Response {} rpc_service Api { Get(Request):Response; }";
        // A call refers to the table in the vector of objects. Let that vector
        // name the other object instead.
        let without_object = |removed: usize| {
            let mut buf = compile_to_bfbs(source);
            let root = refl::root_as_schema(&buf).expect("verified BFBS fixture");
            let kept = root.objects().get(1 - removed)._tab.loc();
            let element = root.objects().bytes().as_ptr() as usize - buf.as_ptr() as usize;
            let element = element + 4 * removed;
            let offset = u32::try_from(kept - element).unwrap();
            buf[element..element + 4].copy_from_slice(&offset.to_le_bytes());
            buf
        };

        // Act
        let request_error = deserialize_resolved_schema(&without_object(0)).unwrap_err();
        let response_error = deserialize_resolved_schema(&without_object(1)).unwrap_err();

        // Assert
        assert!(request_error.to_string().contains("call 'Get' request"));
        assert!(request_error.to_string().contains("'Request'"));
        assert!(response_error.to_string().contains("call 'Get' response"));
        assert!(response_error.to_string().contains("'Response'"));
    }

    #[test]
    fn strict_deserializer_rejects_negative_and_out_of_bounds_object_indices() {
        for index in [-2, 99] {
            // Arrange
            let mut buf =
                compile_to_bfbs("table Child {} table Root { child:Child; } root_type Root;");
            set_first_field_type_index(&mut buf, "Root", index);

            // Act
            let error = deserialize_resolved_schema(&buf).unwrap_err();

            // Assert
            assert!(
                error.to_string().contains(&format!("index {index}")),
                "{error}"
            );
        }
    }

    #[test]
    fn strict_deserializer_rejects_negative_and_out_of_bounds_enum_indices() {
        for index in [-2, 99] {
            // Arrange
            let mut buf = compile_to_bfbs(
                "enum Color:byte { Red } table Root { color:Color; } root_type Root;",
            );
            set_first_field_type_index(&mut buf, "Root", index);

            // Act
            let error = deserialize_resolved_schema(&buf).unwrap_err();

            // Assert
            assert!(
                error.to_string().contains(&format!("index {index}")),
                "{error}"
            );
        }
    }

    #[test]
    fn strict_deserializer_disambiguates_tables_and_structs() {
        // Arrange
        let buf = compile_to_bfbs(
            "struct Point { x:int; } table Child {} table Root { point:Point; child:Child; } root_type Root;",
        );

        // Act
        let schema = deserialize_resolved_schema(&buf).expect("strict BFBS schema");

        // Assert
        let root = schema
            .objects
            .iter()
            .find(|object| object.name == "Root")
            .unwrap();
        assert_eq!(
            root.fields[0].type_.base_type,
            schema::BaseType::BASE_TYPE_STRUCT
        );
        assert_eq!(
            root.fields[1].type_.base_type,
            schema::BaseType::BASE_TYPE_TABLE
        );
        let point = schema
            .objects
            .iter()
            .find(|object| object.name == "Point")
            .unwrap();
        assert_eq!(point.fields[0].offset, Some(0));
    }

    #[test]
    fn valid_bfbs_is_codegen_ready_and_round_trips() {
        // Arrange
        let buf = compile_to_bfbs(
            "struct Point { x:int; } table Root { point:Point; values:[int]; } root_type Root;",
        );

        // Act
        let schema = deserialize_resolved_schema(&buf).expect("strict BFBS schema");
        let generated =
            crate::codegen::generate_rust(&schema, &crate::codegen::CodeGenOptions::default())
                .expect("codegen from BFBS");
        let round_trip = serialize_schema(&schema).expect("round-trip BFBS");

        // Assert
        assert!(generated.contains("pub struct Root"));
        assert_eq!(deserialize_resolved_schema(&round_trip).unwrap(), schema);
    }

    #[test]
    fn official_cpp_bfbs_fixture_is_codegen_ready_and_round_trips() {
        // Arrange
        let buf = include_bytes!("../testdata/official_bfbs/strict_roundtrip.bfbs");

        // Act
        let schema = deserialize_resolved_schema(buf).expect("official C++ BFBS fixture");
        let generated = crate::codegen::generate_rust(
            &schema,
            &crate::codegen::CodeGenOptions {
                gen_object_api: true,
                ..Default::default()
            },
        )
        .expect("codegen from official BFBS");
        let round_trip = serialize_schema(&schema).expect("serialize official schema");

        // Assert
        assert!(generated.contains("pub struct Root"));
        assert_eq!(schema.root_table_index, Some(2));
        assert_eq!(schema.services[0].calls[0].request_index, 0);
        assert_eq!(schema.services[0].calls[0].response_index, 1);
        assert!(schema.enums[0]
            .values
            .iter()
            .all(|value| value.union_type.is_none()));
        assert!(schema.enums[1].values[0].union_type.is_none());
        assert_eq!(deserialize_resolved_schema(&round_trip).unwrap(), schema);
    }
}
