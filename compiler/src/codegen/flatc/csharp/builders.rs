//! Static methods that write tables and structs.

use super::{escape, live_fields, property_name, Generator};
use crate::codegen::flatc::model::{BaseType, FieldDef, StructDef};
use crate::codegen::flatc::text::{convert_snake, Case};
use crate::codegen::CodeGenError;

/// Upstream generates no `Create` method for tables with more fields, because
/// Java could not call it.
const MAX_CREATE_FIELDS: usize = 126;

/// The name of a parameter that takes the value of a field, or its offset.
fn parameter_name(field: &FieldDef) -> String {
    let suffix = if field.is_scalar() { "" } else { "Offset" };
    escape(field.name()) + suffix
}

impl Generator<'_> {
    pub(super) fn gen_struct_builder(
        &self,
        def: &StructDef,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        emit!(
            code,
            "  public static {} Create{}(FlatBufferBuilder builder",
            self.offset_type(def),
            def.name()
        );
        self.gen_struct_args(def, "", 0, code)?;
        code.push_str(") {\n");
        self.gen_struct_body(def, "", 0, false, code)?;
        emit!(
            code,
            "    return new {}(builder.Offset);\n  }}\n",
            self.offset_type(def)
        );
        Ok(())
    }

    /// Parameters for all fields. The names of those of a nested struct start
    /// with the name of its field.
    fn gen_struct_args(
        &self,
        def: &StructDef,
        prefix: &str,
        array_count: usize,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        for field in &def.fields {
            let (ty, array_count) = if field.ty.is_array() {
                (field.ty.vector_type(), array_count + 1)
            } else {
                (field.ty, array_count)
            };
            if self.idl.is_struct(&ty) {
                let prefix = format!("{prefix}{}_", escape(field.name()));
                self.gen_struct_args(self.struct_of(&ty)?, &prefix, array_count, code)?;
                continue;
            }
            emit!(code, ", {}", self.type_basic(&ty));
            if array_count > 0 {
                emit!(code, "[{}]", ",".repeat(array_count - 1));
            }
            emit!(code, " {prefix}{}", property_name(field));
        }
        Ok(())
    }

    /// Statements that write a struct backwards, with its padding.
    fn gen_struct_body(
        &self,
        def: &StructDef,
        prefix: &str,
        index: usize,
        mut in_array: bool,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let indent = "  ".repeat(index + 1);
        emit!(
            code,
            "{indent}  builder.Prep({}, {});\n",
            def.minalign,
            def.bytesize
        );
        for field in def.fields.iter().rev() {
            if field.padding != 0 {
                emit!(code, "{indent}  builder.Pad({});\n", field.padding);
            }
            let nested_prefix = format!("{prefix}{}_", field.name());
            if self.idl.is_struct(&field.ty) {
                let nested = self.struct_of(&field.ty)?;
                self.gen_struct_body(nested, &nested_prefix, index, in_array, code)?;
                continue;
            }
            let is_array = field.ty.is_array();
            let ty = if is_array {
                emit!(
                    code,
                    "{indent}  for (int _idx{index} = {}; _idx{index} > 0; _idx{index}--) {{\n",
                    field.ty.fixed_length
                );
                in_array = true;
                field.ty.vector_type()
            } else {
                field.ty
            };
            if self.idl.is_struct(&ty) {
                let nested = self.struct_of(&ty)?;
                self.gen_struct_body(nested, &nested_prefix, index + 1, in_array, code)?;
            } else {
                let (extra_indent, array_count) = if is_array {
                    ("  ", index + 1)
                } else {
                    ("", index)
                };
                emit!(
                    code,
                    "{extra_indent}{indent}  builder.Put{}({}{prefix}{}",
                    self.builder_method(&ty),
                    self.source_cast(&ty, false),
                    property_name(field)
                );
                if array_count > 0 {
                    let indices: Vec<String> = (0..array_count)
                        .filter(|_| in_array)
                        .map(|i| format!("_idx{i}-1"))
                        .collect();
                    emit!(code, "[{}]", indices.join(","));
                }
                code.push_str(");\n");
            }
            if is_array {
                emit!(code, "{indent}  }}\n");
            }
        }
        Ok(())
    }

    /// Generate the methods that write a table, and return whether there is a
    /// `Create` method.
    pub(super) fn gen_table_builders(
        &self,
        def: &StructDef,
        code: &mut String,
    ) -> Result<bool, CodeGenError> {
        let name = def.name();
        let struct_fields = live_fields(def)
            .filter(|field| self.idl.is_struct(&field.ty))
            .count();
        let other_fields = live_fields(def).count() - struct_fields;
        // Structs have to be written inline, which only the object API can do.
        let has_create = (struct_fields == 0 || self.idl.opts.generate_object_based_api)
            && (1..=MAX_CREATE_FIELDS).contains(&other_fields);
        if has_create {
            self.gen_create_table(def, code)?;
        }
        emit!(
            code,
            "  public static void Start{name}(FlatBufferBuilder builder) {{ builder.StartTable({}); }}\n",
            def.fields.len()
        );
        for (slot, field) in def.fields.iter().enumerate() {
            if field.deprecated {
                continue;
            }
            self.gen_add(slot, field, code)?;
            if field.ty.is_vector() {
                self.gen_vector_builders(field, code);
            }
        }
        let offset_type = self.offset_type(def);
        emit!(
            code,
            "  public static {offset_type} End{name}(FlatBufferBuilder builder) {{\n    int o = builder.EndTable();\n"
        );
        for field in live_fields(def).filter(|field| field.is_required()) {
            emit!(
                code,
                "    builder.Required(o, {});  // {}\n",
                field.offset,
                field.name()
            );
        }
        emit!(code, "    return new {offset_type}(o);\n  }}\n");
        if self.is_root(def) {
            let identifier = if self.idl.file_identifier.is_empty() {
                String::new()
            } else {
                format!(", \"{}\"", self.idl.file_identifier)
            };
            for prefix in ["", "SizePrefixed"] {
                emit!(
                    code,
                    "  public static void Finish{prefix}{name}Buffer(FlatBufferBuilder builder, {offset_type} offset) {{ builder.Finish{prefix}(offset.Value{identifier}); }}\n"
                );
            }
        }
        Ok(has_create)
    }

    /// Generate the method that writes a whole table.
    fn gen_create_table(&self, def: &StructDef, code: &mut String) -> Result<(), CodeGenError> {
        let name = def.name();
        emit!(
            code,
            "  public static {} Create{name}(FlatBufferBuilder builder",
            self.offset_type(def)
        );
        for field in live_fields(def) {
            code.push_str(",\n      ");
            if self.idl.is_struct(&field.ty) {
                emit!(
                    code,
                    "{} {} = null",
                    self.namespaced_object_name(self.struct_of(&field.ty)?),
                    escape(field.name())
                );
            } else {
                let mark = if field.is_scalar_optional() { "?" } else { "" };
                emit!(
                    code,
                    "{}{mark} {} = {}",
                    self.type_basic(&field.ty),
                    parameter_name(field),
                    self.default_argument(field)?
                );
            }
        }
        emit!(
            code,
            ") {{\n    builder.StartTable({});\n",
            def.fields.len()
        );
        // Large fields first leaves the least padding.
        let sizes: &[Option<usize>] = if def.sortbysize {
            &[Some(8), Some(4), Some(2), Some(1)]
        } else {
            &[None]
        };
        for size in sizes {
            for field in live_fields(def).rev() {
                if size.is_some_and(|size| size != field.ty.base_type.size_of()) {
                    continue;
                }
                let value = if self.idl.is_struct(&field.ty) {
                    format!(
                        "{}.Pack(builder, {})",
                        self.type_get(&field.ty)?,
                        escape(field.name())
                    )
                } else {
                    parameter_name(field)
                };
                emit!(
                    code,
                    "    {name}.Add{}(builder, {value});\n",
                    property_name(field)
                );
            }
        }
        emit!(code, "    return {name}.End{name}(builder);\n  }}\n\n");
        Ok(())
    }

    fn gen_add(
        &self,
        slot: usize,
        field: &FieldDef,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let is_optional = field.is_scalar_optional();
        let mut argument = convert_snake(field.name(), Case::LowerCamel);
        if !field.is_scalar() {
            argument.push_str("Offset");
        }
        let argument = escape(&argument);
        let cast = if field.is_scalar() {
            self.source_cast(ty, is_optional)
        } else {
            String::new()
        };
        let access = if field.is_scalar() || ty.base_type == BaseType::Union {
            ""
        } else {
            ".Value"
        };
        // The builder method for optional scalars takes no default.
        let default = if is_optional {
            String::new()
        } else {
            format!(", {}", self.plain_default_value(field)?)
        };
        emit!(
            code,
            "  public static void Add{}(FlatBufferBuilder builder, {}{} {argument}) {{ builder.Add{}({slot}, {cast}{argument}{access}{default}); }}\n",
            property_name(field),
            self.type_basic(ty),
            if is_optional { "?" } else { "" },
            self.builder_method(ty)
        );
        Ok(())
    }

    /// Methods that write a vector.
    fn gen_vector_builders(&self, field: &FieldDef, code: &mut String) {
        let name = property_name(field);
        let element = field.ty.vector_type();
        let alignment = self.idl.inline_alignment(&element);
        let size = self.idl.inline_size(&element);
        if !self.idl.is_struct(&element) {
            let type_name = self.type_basic(&element);
            let cast = if element.base_type.is_scalar() {
                self.source_cast(&element, false)
            } else {
                String::new()
            };
            let access = if matches!(element.base_type, BaseType::Struct | BaseType::String) {
                ".Value"
            } else {
                ""
            };
            emit!(
                code,
                "  public static VectorOffset Create{name}Vector(FlatBufferBuilder builder, {type_name}[] data) {{ builder.StartVector({size}, data.Length, {alignment}); for (int i = data.Length - 1; i >= 0; i--) builder.Add{}({cast}data[i]{access}); return builder.EndVector(); }}\n",
                self.builder_method(&element)
            );
            let block = format!(
                "  public static VectorOffset Create{name}VectorBlock(FlatBufferBuilder builder, "
            );
            emit!(
                code,
                "{block}{type_name}[] data) {{ builder.StartVector({size}, data.Length, {alignment}); builder.Add(data); return builder.EndVector(); }}\n"
            );
            emit!(
                code,
                "{block}ArraySegment<{type_name}> data) {{ builder.StartVector({size}, data.Count, {alignment}); builder.Add(data); return builder.EndVector(); }}\n"
            );
            emit!(
                code,
                "{block}IntPtr dataPtr, int sizeInBytes) {{ builder.StartVector(1, sizeInBytes, 1); builder.Add<{type_name}>(dataPtr, sizeInBytes); return builder.EndVector(); }}\n"
            );
        }
        emit!(
            code,
            "  public static void Start{name}Vector(FlatBufferBuilder builder, int numElems) {{ builder.StartVector({size}, numElems, {alignment}); }}\n"
        );
    }
}
