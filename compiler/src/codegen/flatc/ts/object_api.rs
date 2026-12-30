//! The object API: classes that own their values, upstream `GenObjApi`.

use super::super::model::{BaseType, FieldDef, StructDef};
use super::imports::{Import, Imports, TypeId};
use super::structs::can_create_factory_method;
use super::types::{has_default_value, has_null_default, has_string_member};
use super::{unexpected_type, Generator};
use crate::codegen::CodeGenError;

/// How the object API handles one field.
struct ObjectField {
    /// The type in the class.
    ty: String,
    /// The value that `unpack` reads.
    unpacked: String,
    /// The value of a variable that `pack` declares before it starts the table.
    offset: Option<String>,
    /// The value for the builder if there is no such variable.
    inline: Option<String>,
}

impl Generator<'_> {
    /// Write the end of the reader class and the object API class after it.
    pub(super) fn gen_object_api(
        &self,
        def: &StructDef,
        id: TypeId,
        code: &mut String,
        imports: &mut Imports,
    ) -> Result<(), CodeGenError> {
        let null = self.null;
        let class = self.struct_name(def, true);
        let reader = self.add_import(imports, &def.def.namespace, id).name;
        let has_create = def.fixed || can_create_factory_method(def);
        let first_line_end = if def.fields.is_empty() { "" } else { "\n" };

        let mut unpack = format!("\nunpack(): {class} {{\n  return new {class}({first_line_end}");
        let mut unpack_to = format!("\nunpackTo(_o: {class}): void {{{first_line_end}");
        let mut constructor = format!("constructor({first_line_end}");
        let mut offsets = String::new();
        let mut create = match (has_create, def.fields.is_empty()) {
            (true, true) => format!("  return {reader}.create{}(builder", def.name()),
            (true, false) => format!("  return {reader}.create{}(builder,\n    ", def.name()),
            (false, _) => format!("  {reader}.start{}(builder);\n", def.name()),
        };
        if def.fixed {
            let mut members = Vec::new();
            self.struct_members(def, "this", false, &mut members)?;
            create.push_str(&(members.join(",\n    ") + "\n  "));
        }

        for (index, field) in def.fields.iter().enumerate() {
            if field.deprecated {
                continue;
            }
            let name = self.namer.field(field);
            let default = self.gen_default_value(field, def.fixed, imports)?;
            let object = self.object_field(def, field, &reader, imports)?;
            emit!(unpack, "    {}", object.unpacked);
            emit!(unpack_to, "  _o.{name} = {};", object.unpacked);
            emit!(constructor, "  public {name}: {} = {default}", object.ty);

            if !def.fixed {
                if let Some(offset) = object.offset {
                    emit!(offsets, "  const {name} = {offset};\n");
                }
                let value = object.inline.unwrap_or_else(|| name.clone());
                if has_create {
                    create.push_str(&value);
                } else {
                    if field.is_scalar_optional() {
                        emit!(create, "  if ({value} !== {null})\n  ");
                    }
                    let method = self.namer.method2("add", field);
                    emit!(create, "  {reader}.{method}(builder, {value});\n");
                }
            }

            if index + 1 < def.fields.len() {
                constructor.push_str(",\n");
                if !def.fixed && has_create {
                    create.push_str(",\n    ");
                }
                unpack.push_str(",\n");
            } else {
                constructor.push('\n');
                if !def.fixed {
                    if !offsets.is_empty() {
                        offsets.push('\n');
                    }
                    create.push_str("\n  ");
                }
                unpack.push_str("\n  ");
            }
            unpack_to.push('\n');
        }

        if has_create {
            create.push_str(");");
        } else {
            emit!(create, "return {reader}.end{}(builder);", def.name());
        }
        emit!(code, "{unpack});\n}}\n\n{unpack_to}}}\n}}\n");
        emit!(
            code,
            "\nexport class {class} implements flatbuffers.IGeneratedObject {{\n\
             {constructor}){{}}\n\n\n\
             pack(builder:flatbuffers.Builder): flatbuffers.Offset {{\n\
             {offsets}{create}\n}}\n}}\n"
        );
        Ok(())
    }

    fn object_field(
        &self,
        def: &StructDef,
        field: &FieldDef,
        reader: &str,
        imports: &mut Imports,
    ) -> Result<ObjectField, CodeGenError> {
        let null = self.null;
        let namespace = &def.def.namespace;
        let name = self.namer.field(field);
        let method = self.namer.method(field);
        match field.ty.base_type {
            BaseType::Struct => {
                let ty = self.import_struct(imports, namespace, &field.ty)?;
                let packed = format!("(this.{name} !== {null} ? this.{name}!.pack(builder) : 0)");
                let (offset, inline) = if self.idl.is_struct(&field.ty) {
                    (None, Some(packed))
                } else {
                    (Some(packed), None)
                };
                Ok(ObjectField {
                    ty: format!("{}|{null}", ty.object_name),
                    unpacked: format!(
                        "(this.{method}() !== {null} ? this.{method}()!.unpack() : {null})"
                    ),
                    offset,
                    inline,
                })
            }
            BaseType::Union => {
                let union = self.type_enum(&field.ty)?;
                let members = self.union_members_type(imports, namespace, union, true)?;
                let import = self.import_enum(imports, namespace, &field.ty)?;
                Ok(ObjectField {
                    ty: format!("{members}|{null}"),
                    unpacked: self.unpacked_union(field, &import)?,
                    offset: Some(self.union_offset(&name)),
                    inline: None,
                })
            }
            BaseType::Vector | BaseType::Array => self.object_series(def, field, reader, imports),
            BaseType::None | BaseType::Vector64 => Err(unexpected_type(&field.def)),
            _ => {
                let allow_null = !has_default_value(field) || has_null_default(field);
                let ty = self.gen_type_name(imports, namespace, &field.ty, false, allow_null)?;
                let is_string = field.ty.is_string();
                let string =
                    || format!("(this.{name} !== {null} ? builder.createString(this.{name}!) : 0)");
                Ok(ObjectField {
                    ty,
                    unpacked: format!("this.{method}()"),
                    offset: is_string.then(string),
                    inline: (!is_string).then(|| format!("this.{name}")),
                })
            }
        }
    }

    /// A vector or an array.
    fn object_series(
        &self,
        def: &StructDef,
        field: &FieldDef,
        reader: &str,
        imports: &mut Imports,
    ) -> Result<ObjectField, CodeGenError> {
        let namespace = &def.def.namespace;
        let name = self.namer.field(field);
        let method = self.namer.method(field);
        let element = field.ty.vector_type();
        let element_type = self.gen_type_name(imports, namespace, &element, false, false)?;
        let length = if field.ty.is_array() {
            field.ty.fixed_length.to_string()
        } else {
            format!("this.{}()", self.namer.method2(field, "Length"))
        };
        let accessor = self.list_accessor(&method);
        let create = self.namer.method3("create", field, "Vector");
        let offsets =
            format!("{reader}.{create}(builder, builder.createObjectOffsetList(this.{name}))");

        let (ty, unpacked, offset) = match element.base_type {
            BaseType::Struct => {
                let object = self
                    .import_struct(imports, namespace, &element)?
                    .object_name;
                let offset = if self.idl.is_struct(&element) {
                    let start = self.namer.method3("start", field, "Vector");
                    format!("builder.createStructOffsetList(this.{name}, {reader}.{start})")
                } else {
                    offsets
                };
                let unpacked = format!(
                    "this.bb!.createObjList<{element_type}, {object}>({accessor}, {length})"
                );
                (object, unpacked, offset)
            }
            BaseType::String => (
                "string".to_string(),
                format!("this.bb!.createScalarList<string>({accessor}, {length})"),
                offsets,
            ),
            BaseType::Union => {
                let union = self.type_enum(&element)?;
                let members = self.union_members_type(imports, namespace, union, true)?;
                let import = self.import_enum(imports, namespace, &element)?;
                let unpacked = self.unpacked_union_vector(field, &import, &members)?;
                (members, unpacked, offsets)
            }
            _ => (
                element_type.clone(),
                format!("this.bb!.createScalarList<{element_type}>({accessor}, {length})"),
                format!("{reader}.{create}(builder, this.{name})"),
            ),
        };
        Ok(ObjectField {
            ty: format!("({ty})[]"),
            unpacked,
            offset: Some(offset),
            inline: None,
        })
    }

    /// The function that gives an element to `createObjList` and
    /// `createScalarList`, which use `null` for a missing one. Upstream does
    /// not convert `undefined`, and its code does not compile.
    fn list_accessor(&self, method: &str) -> String {
        if self.idl.opts.ts_undefined_for_optionals {
            format!("(i:number) => this.{method}(i) ?? null")
        } else {
            format!("this.{method}.bind(this)")
        }
    }

    /// Packs a union. `createObjectOffset` knows only `null` for no value;
    /// upstream gives it `undefined` as well, and `pack` throws.
    fn union_offset(&self, name: &str) -> String {
        let offset = format!("builder.createObjectOffset(this.{name})");
        if self.idl.opts.ts_undefined_for_optionals {
            format!("(this.{name} !== undefined ? {offset} : 0)")
        } else {
            offset
        }
    }

    /// Upstream `GenUnionValTS`.
    fn unpacked_union(&self, field: &FieldDef, import: &Import) -> Result<String, CodeGenError> {
        let null = self.null;
        let method = self.namer.method(field);
        let string_case = if has_string_member(self.type_enum(&field.ty)?) {
            "      if(typeof temp === 'string') { return temp; }\n"
        } else {
            ""
        };
        Ok(format!(
            "(() => {{\n      const temp = {}(this.{}(), this.{method}.bind(this));\n      \
             if(temp === {null}) {{ return {null}; }}\n{string_case}      \
             return temp.unpack()\n  }})()",
            import.union_functions.single,
            self.namer.method2(&method, "Type"),
        ))
    }

    fn unpacked_union_vector(
        &self,
        field: &FieldDef,
        import: &Import,
        members: &str,
    ) -> Result<String, CodeGenError> {
        let null = self.null;
        let method = self.namer.method(field);
        let string_case = if has_string_member(self.type_enum(&field.ty)?) {
            "      if(typeof temp === 'string') { ret.push(temp); continue; }\n"
        } else {
            ""
        };
        Ok(format!(
            "(() => {{\n    const ret: ({members})[] = [];\n    \
             for(let targetEnumIndex = 0; targetEnumIndex < this.{}(); ++targetEnumIndex) {{\n      \
             const targetEnum = this.{}(targetEnumIndex);\n      \
             if(targetEnum === {null} || {}[targetEnum!] === 'NONE') {{ continue; }}\n\n      \
             const temp = {}(targetEnum, this.{method}.bind(this), targetEnumIndex);\n      \
             if(temp === {null}) {{ continue; }}\n{string_case}      \
             ret.push(temp.unpack());\n    }}\n    return ret;\n  }})()",
            self.namer.method2(&method, "TypeLength"),
            self.namer.method2(&method, "Type"),
            import.name,
            import.union_functions.list,
        ))
    }
}
