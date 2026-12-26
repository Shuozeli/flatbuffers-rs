//! Accessors, mutators and the comparison of keys.

use super::super::kotlin_writer::{self as kotlin, function, getter_one_line, literal_suffix};
use super::super::model::{BaseType, FieldDef, StructDef, Type};
use super::super::writer::TemplateWriter;
use super::{
    buffer_suffix, cast_to_signed, cast_to_unsigned, getter, lines, long_literal, offset_choice,
    single, KotlinGenerator,
};
use crate::codegen::CodeGenError;

impl KotlinGenerator<'_> {
    /// The function that reads a value of type `ty`.
    pub(super) fn buffer_getter(&self, ty: &Type, buffer: &str) -> String {
        match ty.base_type {
            BaseType::String => "__string".to_string(),
            BaseType::Struct => "__struct".to_string(),
            BaseType::Union => "__union".to_string(),
            BaseType::Vector | BaseType::Array => self.buffer_getter(&ty.vector_type(), buffer),
            BaseType::Bool => format!("0.toByte() != {buffer}.get"),
            base_type => format!("{buffer}.get{}", buffer_suffix(base_type)),
        }
    }

    fn indirect(&self, ty: &Type, index: &str) -> String {
        if self.idl.is_struct(ty) {
            index.to_string()
        } else {
            format!("__indirect({index})")
        }
    }

    pub(super) fn default_value(&self, field: &FieldDef) -> Result<String, CodeGenError> {
        let base_type = field.ty.base_type;
        Ok(if field.is_scalar_optional() {
            "null".to_string()
        } else if base_type.is_float() {
            kotlin::FLOATS.generate(field)?
        } else if base_type.is_bool() {
            (field.constant != "0").to_string()
        } else {
            long_literal(format!("{}{}", field.constant, literal_suffix(base_type)))
        })
    }

    pub(super) fn field_accessors(
        &self,
        w: &mut TemplateWriter,
        def: &StructDef,
        field: &FieldDef,
    ) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let offset = field.offset;
        let name = self.namer.field(field);
        let field_type = self.type_get(def, ty);
        let is_nullable = field.is_scalar_optional()
            || (!field.is_required() && !ty.is_array() && !single(ty).base_type.is_scalar());
        let return_type = format!("{field_type}{}", if is_nullable { "?" } else { "" });
        let read = self.buffer_getter(ty, "bb");
        let cast = cast_to_unsigned(ty);
        let absent = if field.is_required() {
            format!("throw AssertionError(\"No value for (required) field {name}\")")
        } else {
            "null".to_string()
        };
        super::comment(w, &field.def.doc_comment);

        match ty.base_type {
            base_type if base_type.is_scalar() && def.fixed => {
                let value = format!("{read}(bb_pos + {offset}){cast}");
                getter_one_line(w, &name, &return_type, &value);
            }
            base_type if base_type.is_scalar() => {
                let default = self.default_value(field)?;
                let found = format!("{read}(o + bb_pos){cast}");
                getter(
                    w,
                    &name,
                    &return_type,
                    &lines(&[
                        &format!("val o = __offset({offset})"),
                        &format!("return if(o != 0) {found} else {default}"),
                    ]),
                )?;
            }
            BaseType::Struct => {
                getter_one_line(w, &name, &return_type, &format!("{name}({field_type}())"));
                let params = format!("obj: {field_type}");
                if def.fixed {
                    let value = format!("obj.__assign(bb_pos + {offset}, bb)");
                    self.one_line(w, &name, &params, &return_type, false, &value);
                } else {
                    let found = format!("obj.__assign({}, bb)", self.indirect(ty, "o + bb_pos"));
                    function(w, &name, &params, &return_type, false, &|w| {
                        offset_choice(w, offset, &[&found], &absent);
                        Ok(())
                    })?;
                }
            }
            BaseType::String => getter(w, &name, &return_type, &|w| {
                offset_choice(w, offset, &["__string(o + bb_pos)"], &absent);
                Ok(())
            })?,
            BaseType::Vector => self.vector_accessors(w, def, field, &return_type)?,
            BaseType::Array => self.array_accessors(w, field, &field_type),
            BaseType::Union => {
                // Upstream ignores here that a field is required.
                let null = if field.is_required() { &absent } else { "null" };
                let value = one_line_choice(offset, &format!("{read}(obj, o + bb_pos)"), null);
                let params = format!("obj: {field_type}");
                function(w, &name, &params, &return_type, false, &lines(&[&value]))?;
            }
            _ => {
                return Err(CodeGenError::Internal(format!(
                    "field '{}' has a type without an accessor",
                    field.name()
                )))
            }
        }

        self.bytes_accessors(w, field, &name);
        if let Some(nested) = field.nested_flatbuffer {
            let nested = &self.idl.struct_def(nested).def;
            let nested_type = self.reference(def, nested);
            let method = format!("{name}As{}", nested.name);
            let return_type = format!("{nested_type}?");
            getter_one_line(
                w,
                &method,
                &return_type,
                &format!("{method}({nested_type}())"),
            );
            let params = format!("obj: {nested_type}");
            function(w, &method, &params, &return_type, false, &|w| {
                let found = "obj.__assign(__indirect(__vector(o)), bb)";
                offset_choice(w, offset, &[found], "null");
                Ok(())
            })?;
        }
        if self.idl.opts.mutable_buffer && single(ty).base_type.is_scalar() {
            self.mutator(w, def, field)?;
        }
        Ok(())
    }

    /// Access to strings and vectors of scalars as `ByteBuffer`.
    fn bytes_accessors(&self, w: &mut TemplateWriter, field: &FieldDef, name: &str) {
        let size = match field.ty.base_type {
            BaseType::String => 1,
            BaseType::Vector if field.ty.element.is_scalar() => {
                self.idl.inline_size(&field.ty.vector_type())
            }
            _ => return,
        };
        let offset = field.offset;
        let ty = if field.is_required() {
            "ByteBuffer"
        } else {
            "ByteBuffer?"
        };
        let value = format!("__vector_as_bytebuffer({offset}, {size})");
        getter_one_line(w, &format!("{name}AsByteBuffer"), ty, &value);
        let method = format!("{name}InByteBuffer");
        let value = format!("__vector_in_bytebuffer(_bb, {offset}, {size})");
        self.one_line(w, &method, "_bb: ByteBuffer", ty, false, &value);
    }

    fn vector_accessors(
        &self,
        w: &mut TemplateWriter,
        def: &StructDef,
        field: &FieldDef,
        return_type: &str,
    ) -> Result<(), CodeGenError> {
        let element = field.ty.vector_type();
        let offset = field.offset;
        let name = self.namer.field(field);
        let field_type = self.type_get(def, &element);
        if element.base_type == BaseType::Struct {
            let value = format!("{name}({field_type}(), j)");
            self.one_line(w, &name, "j: Int", return_type, false, &value);
        }
        let params = match element.base_type {
            BaseType::Struct | BaseType::Union => format!("obj: {field_type}, j: Int"),
            _ => "j: Int".to_string(),
        };
        let index = format!("__vector(o) + j * {}", self.idl.inline_size(&element));
        let read = self.buffer_getter(&element, "bb");
        let found = match element.base_type {
            BaseType::Struct => format!("obj.__assign({}, bb)", self.indirect(&element, &index)),
            BaseType::Union => format!("{read}(obj, {index})"),
            _ => format!("{read}({index}){}", cast_to_unsigned(&element)),
        };
        let absent = if field.is_required() {
            format!(
                "throw IndexOutOfBoundsException(\"Index out of range: $j, vector {name} is empty\")"
            )
        } else {
            absent_element(element.base_type).to_string()
        };
        function(w, &name, &params, return_type, false, &|w| {
            offset_choice(w, offset, &[&found], &absent);
            Ok(())
        })?;
        let length = one_line_choice(offset, "__vector_len(o)", "0");
        getter(w, &format!("{name}Length"), "Int", &lines(&[&length]))?;

        let table = self.idl.type_struct(&element).filter(|def| !def.fixed);
        let key = table.and_then(|def| def.fields.iter().find(|field| field.key));
        if let Some(key) = key {
            let key_type = self.type_get(def, &key.ty);
            let method = self.namer.method2(field, "ByKey");
            let object_params = format!("obj: {field_type}, key: {key_type}");
            for (params, object) in [(format!("key: {key_type}"), "null"), (object_params, "obj")] {
                let found = format!("{field_type}.__lookup_by_key({object}, __vector(o), key, bb)");
                function(
                    w,
                    &method,
                    &params,
                    &format!("{field_type}?"),
                    false,
                    &|w| {
                        offset_choice(w, offset, &[&found], "null");
                        Ok(())
                    },
                )?;
            }
        }
        Ok(())
    }

    /// Elements of a fixed-length array, which only structs can have.
    fn array_accessors(&self, w: &mut TemplateWriter, field: &FieldDef, field_type: &str) {
        let element = field.ty.vector_type();
        let name = self.namer.field(field);
        let position = self.array_position(field);
        if element.base_type == BaseType::Struct {
            let value = format!("{name}({field_type}(), j)");
            self.one_line(w, &name, "j: Int", field_type, false, &value);
            let params = format!("obj: {field_type}, j: Int");
            let value = format!("obj.__assign({position}, bb)");
            self.one_line(w, &name, &params, field_type, false, &value);
        } else {
            let read = self.buffer_getter(&element, "bb");
            let value = format!("{read}({position}){}", cast_to_unsigned(&element));
            self.one_line(w, &name, "j: Int", field_type, false, &value);
        }
    }

    fn array_position(&self, field: &FieldDef) -> String {
        let size = self.idl.inline_size(&field.ty.vector_type());
        format!("bb_pos + {} + j * {size}", field.offset)
    }

    fn mutator(
        &self,
        w: &mut TemplateWriter,
        def: &StructDef,
        field: &FieldDef,
    ) -> Result<(), CodeGenError> {
        let ty = single(&field.ty);
        let method = self.namer.legacy_kotlin_method("mutate", field, "");
        let name = self.namer.field(field);
        let value = if ty.base_type.is_bool() {
            format!("(if({name}) 1 else 0).toByte()")
        } else {
            name.clone()
        };
        let position = if field.ty.is_array() {
            self.array_position(field)
        } else if field.ty.is_vector() {
            format!("__vector(o) + j * {}", self.idl.inline_size(&ty))
        } else if def.fixed {
            format!("bb_pos + {}", field.offset)
        } else {
            "o + bb_pos".to_string()
        };
        let index = if field.ty.is_series() { "j: Int, " } else { "" };
        let params = format!("{index}{name}: {}", ty.base_type.kotlin_type());
        let put = format!(
            "bb.put{}({position}, {value}{})",
            buffer_suffix(ty.base_type),
            cast_to_signed(&ty)
        );
        if def.fixed {
            self.one_line(w, &method, &params, "ByteBuffer", false, &put);
            return Ok(());
        }
        function(w, &method, &params, "Boolean", false, &|w| {
            offset_choice(w, field.offset, &[&put, "true"], "false");
            Ok(())
        })
    }

    pub(super) fn keys_compare(
        &self,
        w: &mut TemplateWriter,
        key: &FieldDef,
    ) -> Result<(), CodeGenError> {
        let offset = key.offset;
        w.add("override \\");
        let params = "o1: Int, o2: Int, _bb: ByteBuffer";
        function(w, "keysCompare", params, "Int", false, &|w| {
            if key.ty.is_string() {
                for i in [1, 2] {
                    w.add(format!("var key_{i} = __offset({offset}, o{i}, _bb)"));
                    w.add(format!("key_{i} += _bb.getInt(key_{i})"));
                }
                w.add(
                    "return __compare_keys(_bb, key_1 + 4, _bb.getInt(key_1), \
                     _bb, key_2 + 4, _bb.getInt(key_2))",
                );
                return Ok(());
            }
            let read = self.buffer_getter(&key.ty, "_bb");
            let cast = cast_to_unsigned(&key.ty);
            for i in [1, 2] {
                w.add(format!(
                    "val val_{i} = {read}(__offset({offset}, o{i}, _bb)){cast}"
                ));
            }
            // Upstream subtracts signed numbers, which can overflow.
            w.add("return val_1.compareTo(val_2)");
            Ok(())
        })
    }
}

fn one_line_choice(offset: usize, found: &str, absent: &str) -> String {
    format!("val o = __offset({offset}); return if (o != 0) {found} else {absent}")
}

/// What reading an element of an absent vector returns.
fn absent_element(base_type: BaseType) -> &'static str {
    match base_type {
        BaseType::Float => "0.0f",
        BaseType::Double => "0.0",
        BaseType::Bool => "false",
        BaseType::ULong => "0uL",
        BaseType::UInt | BaseType::UChar | BaseType::UShort | BaseType::UType => "0u",
        base_type if base_type.is_scalar() => "0",
        _ => "null",
    }
}
