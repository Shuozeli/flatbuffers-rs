//! Properties and methods that read and overwrite the fields of a buffer.

use super::{
    accessibility, escape, gen_comment, has_string_member, is_none, member_name, property_name,
    unsupported, Generator, TRIPLE_SLASH,
};
use crate::codegen::flatc::model::{BaseType, FieldDef, StructDef};
use crate::codegen::flatc::text::{convert_snake, Case};
use crate::codegen::CodeGenError;

impl Generator<'_> {
    pub(super) fn gen_field(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        gen_comment(&field.def.doc_comment, code, &TRIPLE_SLASH, "  ");
        let ty = &field.ty;
        match ty.base_type {
            base_type if base_type.is_scalar() => self.gen_scalar(def, field, code)?,
            BaseType::Struct => self.gen_struct_property(def, field, code)?,
            BaseType::String => emit!(
                code,
                "  public string {} {{ get {{ int o = __p.__offset({}); return o != 0 ? __p.__string(o + __p.bb_pos) : null; }} }}\n",
                member_name(def, field),
                field.offset
            ),
            BaseType::Vector | BaseType::Array => self.gen_element_method(def, field, code)?,
            BaseType::Union => self.gen_union_methods(def, field, code)?,
            _ => return Err(unsupported(&field.def, "unsupported field type")),
        }
        if ty.is_vector() {
            self.gen_vector_methods(def, field, code)?;
        }
        if (ty.is_vector() && ty.element.is_scalar()) || ty.is_string() {
            self.gen_bytes_methods(field, code);
        }
        if ty.is_array() && def.fixed && ty.element.is_scalar() {
            self.gen_array_bytes_methods(def, field, code);
        }
        if let Some(nested) = field.nested_flatbuffer {
            let nested = self.idl.struct_def(nested);
            let name = self.namespaced_name(&nested.def);
            emit!(
                code,
                "  public {name}? Get{}As{}() {{ int o = __p.__offset({}); return o != 0 ? ({name}?)(new {name}()).__assign(__p.__indirect(__p.__vector(o)), __p.bb) : null; }}\n",
                property_name(field),
                nested.name(),
                field.offset
            );
        }
        if self.idl.opts.mutable_buffer {
            self.gen_mutator(def, field, code)?;
        }
        if self.idl.opts.java_primitive_has_method && field.is_scalar() && !def.fixed {
            emit!(
                code,
                "  public static final int VT_{} = {};\n",
                convert_snake(field.name(), Case::ScreamingSnake),
                field.offset
            );
        }
        Ok(())
    }

    fn gen_scalar(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let mark = if field.is_scalar_optional() { "?" } else { "" };
        let type_name = format!("{}{mark}", self.type_get(ty)?);
        let getter = self.destination_cast(ty) + &Self::getter(ty);
        emit!(
            code,
            "  public {type_name} {} {{ get {{ ",
            member_name(def, field)
        );
        if def.fixed {
            emit!(
                code,
                "return {getter}(__p.bb_pos + {}); }} }}\n",
                field.offset
            );
        } else {
            // The name of an enum member needs no cast, but `null` does.
            let cast = if ty.enum_def.is_none() || field.is_scalar_optional() {
                format!("({type_name})")
            } else {
                String::new()
            };
            emit!(
                code,
                "int o = __p.__offset({}); return o != 0 ? {getter}(o + __p.bb_pos) : {cast}{}; }} }}\n",
                field.offset,
                self.default_value(field)?
            );
        }
        Ok(())
    }

    fn gen_struct_property(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let name = self.type_get(&field.ty)?;
        let member = member_name(def, field);
        let offset = field.offset;
        if def.fixed {
            emit!(
                code,
                "  public {name} {member} {{ get {{ return (new {name}()).__assign(__p.bb_pos + {offset}, __p.bb); }} }}\n"
            );
        } else {
            let position = if self.idl.is_struct(&field.ty) {
                "o + __p.bb_pos"
            } else {
                "__p.__indirect(o + __p.bb_pos)"
            };
            emit!(
                code,
                "  public {name}? {member} {{ get {{ int o = __p.__offset({offset}); return o != 0 ? ({name}?)(new {name}()).__assign({position}, __p.bb) : null; }} }}\n"
            );
        }
        Ok(())
    }

    /// The method that returns one element of a vector or an array.
    fn gen_element_method(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let element = ty.vector_type();
        let type_name = self.type_get(ty)?;
        let member = member_name(def, field);
        let offset = field.offset;
        let size = self.idl.inline_size(&element);
        let (start, position) = if ty.is_array() {
            (
                "return ".to_string(),
                format!("__p.bb_pos + {offset} + j * {size}"),
            )
        } else {
            (
                format!("int o = __p.__offset({offset}); return o != 0 ? "),
                format!("__p.__vector(o) + j * {size}"),
            )
        };
        let nullable = if def.fixed { "" } else { "?" };
        let (signature, mut value, fallback) = match element.base_type {
            BaseType::Struct => {
                let position = if self.idl.is_struct(&element) {
                    position.clone()
                } else {
                    format!("__p.__indirect({position})")
                };
                let cast = if def.fixed {
                    String::new()
                } else {
                    format!("({type_name}?)")
                };
                (
                    format!("{type_name}{nullable} {member}(int j)"),
                    format!("{cast}(new {type_name}()).__assign({position}, __p.bb)"),
                    "null".to_string(),
                )
            }
            BaseType::Union => (
                format!("TTable{nullable} {member}<TTable>(int j) where TTable : struct, IFlatbufferObject"),
                format!("(TTable?)__p.__union<TTable>({position})"),
                "null".to_string(),
            ),
            base_type => {
                let fallback = if base_type.is_bool() {
                    "false".to_string()
                } else if base_type.is_scalar() {
                    format!("({type_name})0")
                } else {
                    "null".to_string()
                };
                (
                    format!("{type_name} {member}(int j)"),
                    format!(
                        "{}{}({position})",
                        self.destination_cast(ty),
                        Self::getter(ty)
                    ),
                    fallback,
                )
            }
        };
        if !ty.is_array() {
            emit!(value, " : {fallback}");
        }
        emit!(code, "  public {signature} {{ {start}{value}; }}\n");
        if element.base_type == BaseType::Union && has_string_member(self.enum_of(&element)?) {
            emit!(
                code,
                "  public string {}AsString(int j) {{ {start}__p.__string({position}) : null; }}\n",
                property_name(field)
            );
        }
        Ok(())
    }

    fn gen_union_methods(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let member = member_name(def, field);
        let offset = field.offset;
        emit!(
            code,
            "  public TTable? {member}<TTable>() where TTable : struct, IFlatbufferObject {{ int o = __p.__offset({offset}); return o != 0 ? (TTable?)__p.__union<TTable>(o + __p.bb_pos) : null; }}\n"
        );
        let union_def = self.enum_of(&field.ty)?;
        if has_string_member(union_def) {
            emit!(
                code,
                "  public string {}AsString() {{ int o = __p.__offset({offset}); return o != 0 ? __p.__string(o + __p.bb_pos) : null; }}\n",
                property_name(field)
            );
        }
        for val in union_def.vals.iter().filter(|val| !is_none(val)) {
            let ty = &val.union_type;
            let type_name = self.type_get(ty)?;
            let access = self
                .idl
                .type_struct(ty)
                .map_or("public", |target| accessibility(&target.def));
            let value = if ty.is_string() {
                format!("{member}AsString()")
            } else {
                format!("{member}<{type_name}>().Value")
            };
            emit!(
                code,
                "  {access} {type_name} {member}As{}() {{ return {value}; }}\n",
                val.name
            );
        }
        Ok(())
    }

    /// The length of a vector, and the access by key.
    fn gen_vector_methods(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let offset = field.offset;
        emit!(
            code,
            "  public int {}Length {{ get {{ int o = __p.__offset({offset}); return o != 0 ? __p.__vector_len(o) : 0; }} }}\n",
            member_name(def, field)
        );
        let element = field.ty.vector_type();
        if !self.idl.is_table(&element) {
            return Ok(());
        }
        let target = self.struct_of(&element)?;
        if let Some(key) = target.fields.iter().find(|field| field.key) {
            let name = self.namespaced_name(&target.def);
            emit!(
                code,
                "  public {name}? {}ByKey({} key) {{ int o = __p.__offset({offset}); return o != 0 ? {name}.__lookup_by_key(__p.__vector(o), key, __p.bb) : null; }}\n",
                property_name(field),
                self.type_get(&key.ty)?
            );
        }
        Ok(())
    }

    /// Access to all elements of a string or a vector of scalars at once.
    fn gen_bytes_methods(&self, field: &FieldDef, code: &mut String) {
        let name = property_name(field);
        let offset = field.offset;
        let element = field.ty.vector_type();
        let type_name = self.type_basic(&element);
        let size = element.base_type.size_of();
        code.push_str("#if ENABLE_SPAN_T\n");
        emit!(
            code,
            "  public Span<{type_name}> Get{name}Bytes() {{ return __p.__vector_as_span<{type_name}>({offset}, {size}); }}\n"
        );
        code.push_str("#else\n");
        emit!(
            code,
            "  public ArraySegment<byte>? Get{name}Bytes() {{ return __p.__vector_as_arraysegment({offset}); }}\n"
        );
        code.push_str("#endif\n");
        emit!(code, "  public {type_name}[] Get{name}Array() {{ ");
        if element.is_enum() {
            // `__vector_as_array` does not work for enums.
            emit!(
                code,
                "int o = __p.__offset({offset}); if (o == 0) return null; int p = __p.__vector(o); int l = __p.__vector_len(o); {type_name}[] a = new {type_name}[l]; for (int i = 0; i < l; i++) {{ a[i] = {}{}(p + i * {size}); }} return a;",
                self.destination_cast(&element),
                Self::getter(&element)
            );
        } else {
            emit!(code, "return __p.__vector_as_array<{type_name}>({offset});");
        }
        code.push_str(" }\n");
    }

    /// The length of an array in a struct, and its memory.
    fn gen_array_bytes_methods(&self, def: &StructDef, field: &FieldDef, code: &mut String) {
        let name = member_name(def, field);
        let offset = field.offset;
        let element = field.ty.vector_type();
        let type_name = self.type_basic(&element);
        let length = field.ty.fixed_length;
        let size = length as usize * element.base_type.size_of();
        let span = format!("__p.bb.ToSpan(__p.bb_pos + {offset}, {size})");
        let span = if element.base_type == BaseType::UChar {
            span
        } else {
            format!("System.Runtime.InteropServices.MemoryMarshal.Cast<byte, {type_name}>({span})")
        };
        emit!(code, "  public const int {name}Length = {length};\n");
        code.push_str("#if ENABLE_SPAN_T\n");
        emit!(
            code,
            "  public Span<{type_name}> Get{name}Bytes() {{ return {span}; }}\n"
        );
        code.push_str("#else\n");
        emit!(
            code,
            "  public ArraySegment<byte>? Get{name}Bytes() {{ return __p.bb.ToArraySegment(__p.bb_pos + {offset}, {size});}}\n"
        );
        code.push_str("#endif\n");
    }

    /// The method that overwrites a scalar field or element.
    fn gen_mutator(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let single = if ty.is_series() {
            ty.vector_type()
        } else {
            *ty
        };
        if !single.base_type.is_scalar() || self.idl.is_union(ty) {
            return Ok(());
        }
        let argument = escape(field.name());
        let value = if single.base_type.is_bool() {
            format!("(byte)({argument} ? 1 : 0)")
        } else {
            argument.clone()
        };
        let offset = field.offset;
        let size = self.idl.inline_size(&single);
        let position = match ty.base_type {
            BaseType::Array => format!("__p.bb_pos + {offset} + j * {size}"),
            BaseType::Vector => format!("__p.__vector(o) + j * {size}"),
            _ if def.fixed => format!("__p.bb_pos + {offset}"),
            _ => "o + __p.bb_pos".to_string(),
        };
        let index = if ty.is_series() { "int j, " } else { "" };
        let signature = format!(
            "Mutate{}({index}{} {argument})",
            property_name(field),
            self.type_get(&single)?
        );
        let put = format!(
            "{}({position}, {}{value})",
            Self::setter(&single),
            self.source_cast(ty, false)
        );
        if def.fixed {
            emit!(code, "  public void {signature} {{ {put}; }}\n");
        } else {
            emit!(
                code,
                "  public bool {signature} {{ int o = __p.__offset({offset}); if (o != 0) {{ {put}; return true; }} else {{ return false; }} }}\n"
            );
        }
        Ok(())
    }
}
