//! The types that a parser knows, for `structs_` and `enums_`.

use std::ffi::c_void;

use flatc_rs_compiler::proto::{ParsedProto, ProtoField};
use flatc_rs_compiler::schema::resolved::{ResolvedField, ResolvedObject, ResolvedSchema};
use flatc_rs_compiler::schema::BaseType;

use crate::ffi::Bytes;

/// Gets the definitions. All enums and objects come before the first field.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DefinitionVisitor {
    context: *mut c_void,
    /// Name, full name, whether it is a union.
    enumeration: unsafe extern "C" fn(*mut c_void, Bytes, Bytes, bool),
    /// Name, full name, whether it is a struct.
    object: unsafe extern "C" fn(*mut c_void, Bytes, Bytes, bool),
    /// The index of the object and its field.
    field: unsafe extern "C" fn(*mut c_void, usize, Field),
    /// The index of the root table, if there is one.
    root: unsafe extern "C" fn(*mut c_void, usize),
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Field {
    name: Bytes,
    /// The numbers of `reflection.fbs`.
    base_type: u8,
    element: u8,
    fixed_length: u16,
    /// Indices in the order of the calls, or -1.
    object: i32,
    enumeration: i32,
    is_deprecated: bool,
    is_required: bool,
    is_optional: bool,
}

/// The methods are only called with a visitor from the glue.
impl DefinitionVisitor {
    /// # Safety
    ///
    /// `self` must have the functions of the glue with a valid context.
    pub unsafe fn visit_schema(self, schema: &ResolvedSchema) {
        // SAFETY: as promised by the caller.
        unsafe {
            for definition in &schema.enums {
                let full_name = definition.fully_qualified_name();
                self.add_enum(&definition.name, &full_name, definition.is_union);
            }
            for object in &schema.objects {
                self.add_object(
                    &object.name,
                    &object.fully_qualified_name(),
                    object.is_struct,
                );
            }
            for (index, object) in schema.objects.iter().enumerate() {
                for field in &object.fields {
                    (self.field)(self.context, index, schema_field(object, field));
                }
            }
            if let Some(index) = schema.root_table_index {
                (self.root)(self.context, index);
            }
        }
    }

    /// # Safety
    ///
    /// `self` must have the functions of the glue with a valid context.
    pub unsafe fn visit_proto(self, proto: &ParsedProto) {
        // SAFETY: as promised by the caller.
        unsafe {
            for definition in proto.enums() {
                self.add_enum(&definition.name, &definition.full_name, definition.is_union);
            }
            let tables = proto.tables();
            for table in &tables {
                self.add_object(&table.name, &table.full_name, false);
            }
            for (index, table) in tables.iter().enumerate() {
                for field in &table.fields {
                    (self.field)(self.context, index, proto_field(field));
                }
            }
        }
    }

    unsafe fn add_enum(self, name: &str, full_name: &str, is_union: bool) {
        let (name, full_name) = (name.as_bytes().into(), full_name.as_bytes().into());
        // SAFETY: as promised by the caller.
        unsafe { (self.enumeration)(self.context, name, full_name, is_union) };
    }

    unsafe fn add_object(self, name: &str, full_name: &str, is_struct: bool) {
        let (name, full_name) = (name.as_bytes().into(), full_name.as_bytes().into());
        // SAFETY: as promised by the caller.
        unsafe { (self.object)(self.context, name, full_name, is_struct) };
    }
}

fn schema_field(object: &ResolvedObject, field: &ResolvedField) -> Field {
    let ty = &field.type_;
    let used_type = ty.element_type.unwrap_or(ty.base_type);
    let is_object = matches!(
        used_type,
        BaseType::BASE_TYPE_TABLE | BaseType::BASE_TYPE_STRUCT
    );
    let index = ty.index.unwrap_or(-1);
    let is_table = !object.is_struct;
    let is_required = is_table && field.must_be_present();
    let is_optional = if ty.base_type.is_scalar() {
        field.is_optional
    } else {
        !is_required && field.default_string.is_none()
    };
    Field {
        name: field.name.as_bytes().into(),
        base_type: ty.base_type.to_reflection_byte(),
        element: ty.element_type_or_none().to_reflection_byte(),
        fixed_length: ty
            .fixed_length
            .and_then(|length| u16::try_from(length).ok())
            .unwrap_or(0),
        object: if is_object { index } else { -1 },
        enumeration: if is_object { -1 } else { index },
        is_deprecated: field.is_deprecated,
        is_required,
        is_optional: is_table && is_optional,
    }
}

fn proto_field(field: &ProtoField) -> Field {
    let index = |index: Option<usize>| index.and_then(|index| i32::try_from(index).ok());
    let (base_type, element) = if field.is_repeated {
        (BaseType::BASE_TYPE_VECTOR, field.base_type)
    } else {
        (field.base_type, BaseType::BASE_TYPE_NONE)
    };
    Field {
        name: field.name.as_bytes().into(),
        base_type: base_type.to_reflection_byte(),
        element: element.to_reflection_byte(),
        fixed_length: 0,
        object: index(field.table).unwrap_or(-1),
        enumeration: index(field.enumeration).unwrap_or(-1),
        is_deprecated: false,
        is_required: field.is_required,
        is_optional: !base_type.is_scalar() && !field.is_required,
    }
}
