//! Reader classes with their static builder methods, upstream `GenStruct`.

use super::super::model::{BaseType, FieldDef, StructDef, Type};
use super::imports::{Imports, TypeId};
use super::types::{has_default_value, has_null_default, is_long};
use super::{unexpected_type, Generator};
use crate::codegen::CodeGenError;

type Done = Result<(), CodeGenError>;

/// ` + 4`, or nothing for 0.
fn maybe_add(value: usize) -> String {
    if value == 0 {
        String::new()
    } else {
        format!(" + {value}")
    }
}

/// ` * 4`, or nothing for 1.
fn maybe_scale(value: usize) -> String {
    if value == 1 {
        String::new()
    } else {
        format!(" * {value}")
    }
}

/// Whether there is a `createX` function: upstream `CanCreateFactoryMethod`.
pub(super) fn can_create_factory_method(def: &StructDef) -> bool {
    let mut others = def.fields.iter().skip(1);
    others.all(|field| field.ty.base_type != BaseType::Struct)
}

/// The statement that begins an accessor of a table.
fn table_offset(field: &FieldDef) -> String {
    format!(
        "  const offset = this.bb!.__offset(this.bb_pos, {});\n  return ",
        field.offset
    )
}

impl Generator<'_> {
    pub(super) fn gen_struct(
        &self,
        def: &StructDef,
        id: TypeId,
        code: &mut String,
        imports: &mut Imports,
    ) -> Done {
        let opts = self.idl.opts;
        let null = self.null;
        // No other type may refer to the root.
        if self.is_root(id) {
            self.add_import(imports, &def.def.namespace, id);
        }
        let name = self.struct_name(def, false);

        Self::gen_doc_comment(&def.def.doc_comment, code, "");
        emit!(code, "export class {name}");
        if opts.generate_object_based_api {
            let object = self.struct_name(def, true);
            emit!(code, " implements flatbuffers.IUnpackableObject<{object}>");
        }
        emit!(
            code,
            " {{\n  bb: flatbuffers.ByteBuffer|{null} = {null};\n  bb_pos = 0;\n"
        );
        emit!(
            code,
            "  __init(i:number, bb:flatbuffers.ByteBuffer):{name} {{\n"
        );
        code.push_str("  this.bb_pos = i;\n  this.bb = bb;\n  return this;\n}\n\n");

        if !def.fixed {
            self.gen_root_accessor(def, &name, false, code);
            self.gen_root_accessor(def, &name, true, code);
            let identifier = &self.idl.file_identifier;
            if self.is_root(id) && !identifier.is_empty() {
                emit!(
                    code,
                    "static bufferHasIdentifier(bb:flatbuffers.ByteBuffer):boolean {{\n  \
                     return bb.__has_identifier({});\n}}\n\n",
                    single_quoted(identifier)
                );
            }
        }

        for field in def.fields.iter().filter(|field| !field.deprecated) {
            self.gen_accessor(def, field, code, imports)?;
            code.push_str("}\n\n");
            if opts.mutable_buffer && field.is_scalar() && !self.idl.is_union(&field.ty) {
                self.gen_mutator(def, field, code, imports)?;
            }
            if field.ty.base_type == BaseType::Vector {
                self.gen_vector_helpers(field, code);
            }
        }

        if opts.generate_name_strings {
            let full_name = def.def.fully_qualified_name();
            emit!(
                code,
                "static getFullyQualifiedName(): \"{full_name}\" {{\n  \
                 return '{full_name}';\n}}\n\n"
            );
        }

        if def.fixed {
            emit!(
                code,
                "static sizeOf():number {{\n  return {};\n}}\n\n",
                def.bytesize
            );
            let mut arguments = String::new();
            self.gen_struct_arguments(def, def, "", &mut arguments, imports)?;
            emit!(
                code,
                "static create{}(builder:flatbuffers.Builder{arguments}):flatbuffers.Offset {{\n",
                def.name()
            );
            self.gen_struct_body(def, "", code)?;
            code.push_str("  return builder.offset();\n}\n\n");
        } else {
            self.gen_table_builder(def, id, &name, code, imports)?;
        }

        if !def.fixed && !self.idl.services.is_empty() {
            let import = self.add_import(imports, &def.def.namespace, id);
            emit!(
                code,
                "\nserialize():Uint8Array {{\n  return this.bb!.bytes();\n}}\n\n\
                 static deserialize(buffer: Uint8Array):{} {{\n  \
                 return {}.getRootAs{}(new flatbuffers.ByteBuffer(buffer))\n}}\n",
                self.namer.escape_keyword(def.name()),
                import.name,
                def.name()
            );
        }

        if opts.generate_object_based_api {
            self.gen_object_api(def, id, code, imports)?;
        } else {
            code.push_str("}\n");
        }
        Ok(())
    }

    fn is_root(&self, id: TypeId) -> bool {
        self.idl.root_struct_def.map(TypeId::Struct) == Some(id)
    }

    fn gen_root_accessor(
        &self,
        def: &StructDef,
        name: &str,
        size_prefixed: bool,
        code: &mut String,
    ) {
        let prefix = if size_prefixed { "SizePrefixed" } else { "" };
        emit!(
            code,
            "static get{prefix}RootAs{}(bb:flatbuffers.ByteBuffer, obj?:{name}):{name} {{\n",
            def.name()
        );
        if size_prefixed {
            code.push_str("  bb.setPosition(bb.position() + flatbuffers.SIZE_PREFIX_LENGTH);\n");
        }
        emit!(
            code,
            "  return (obj || new {}()).__init(bb.readInt32(bb.position()) + bb.position(), \
             bb);\n}}\n\n",
            self.namer.type_(name)
        );
    }

    /// The accessor of a field without the brace that ends it.
    fn gen_accessor(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
        imports: &mut Imports,
    ) -> Done {
        Self::gen_doc_comment(&field.def.doc_comment, code, "");
        match field.ty.base_type {
            BaseType::Struct => self.gen_struct_accessor(def, field, code, imports),
            BaseType::Array => self.gen_array_accessor(def, field, code, imports),
            BaseType::Vector => self.gen_vector_accessor(def, field, code, imports),
            BaseType::Union => {
                let null = self.null;
                let union_type = Self::union_generic_type(self.type_enum(&field.ty)?);
                emit!(
                    code,
                    "{}<T extends flatbuffers.Table>(obj:{union_type}):{union_type}|{null} {{\n\
                     {}offset ? {} : {null};\n",
                    self.namer.method(field),
                    table_offset(field),
                    self.gen_getter(&field.ty, "(obj, this.bb_pos + offset)")?
                );
                Ok(())
            }
            BaseType::None | BaseType::Vector64 => Err(unexpected_type(&field.def)),
            _ => self.gen_scalar_accessor(def, field, code, imports),
        }
    }

    /// The accessor of a number or a string.
    fn gen_scalar_accessor(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
        imports: &mut Imports,
    ) -> Done {
        let null = self.null;
        let namespace = &def.def.namespace;
        let is_string = field.ty.is_string();
        let allows_null = !field.is_required() && !has_default_value(field);
        let method = self.namer.method(field);
        if is_string {
            let or_null = if allows_null {
                format!("|{null}")
            } else {
                String::new()
            };
            emit!(
                code,
                "{method}():string{or_null}\n\
                 {method}(optionalEncoding:flatbuffers.Encoding):string|Uint8Array{or_null}\n\
                 {method}(optionalEncoding?:any"
            );
        } else {
            emit!(code, "{method}(");
        }
        let allows_null = if field.ty.enum_def.is_some() {
            field.is_optional()
        } else {
            allows_null
        };
        let ty = self.gen_type_name(imports, namespace, &field.ty, false, allows_null)?;
        emit!(code, "):{ty} {{\n");

        if def.fixed {
            let arguments = format!("(this.bb_pos{})", maybe_add(field.offset));
            let getter = self.gen_getter(&field.ty, &arguments)?;
            emit!(code, "  return {getter};\n");
            return Ok(());
        }
        let arguments = if is_string {
            "(this.bb_pos + offset, optionalEncoding)"
        } else {
            "(this.bb_pos + offset)"
        };
        let getter = self.gen_getter(&field.ty, arguments)?;
        let offset = table_offset(field);
        if field.is_required() {
            emit!(code, "{offset}{getter};\n");
        } else {
            let default = self.gen_default_value(field, def.fixed, imports)?;
            emit!(code, "{offset}offset ? {getter} : {default};\n");
        }
        Ok(())
    }

    fn gen_struct_accessor(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
        imports: &mut Imports,
    ) -> Done {
        let null = self.null;
        let ty = self
            .import_struct(imports, &def.def.namespace, &field.ty)?
            .name;
        let new = self.namer.type_(&ty);
        emit!(
            code,
            "{}(obj?:{ty}):{ty}|{null} {{\n",
            self.namer.method(field)
        );
        if def.fixed {
            emit!(
                code,
                "  return (obj || new {new}()).__init(this.bb_pos{}, this.bb!);\n",
                maybe_add(field.offset)
            );
        } else {
            let position = if self.idl.is_struct(&field.ty) {
                "this.bb_pos + offset"
            } else {
                "this.bb!.__indirect(this.bb_pos + offset)"
            };
            emit!(
                code,
                "{}offset ? (obj || new {new}()).__init({position}, this.bb!) : {null};\n",
                table_offset(field)
            );
        }
        Ok(())
    }

    fn gen_array_accessor(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
        imports: &mut Imports,
    ) -> Done {
        let element = field.ty.vector_type();
        let index = format!(
            "this.bb_pos + {} + index{}",
            field.offset,
            maybe_scale(self.idl.inline_size(&element))
        );
        let value = self.gen_element_accessor(def, field, &index, code, imports)?;
        emit!(code, "    return {value};\n");
        Ok(())
    }

    fn gen_vector_accessor(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
        imports: &mut Imports,
    ) -> Done {
        let element = field.ty.vector_type();
        let index = format!(
            "this.bb!.__vector(this.bb_pos + offset) + index{}",
            maybe_scale(self.idl.inline_size(&self.stored_type(&element)))
        );
        let value = self.gen_element_accessor(def, field, &index, code, imports)?;
        let default = match element.base_type {
            BaseType::Bool => "false",
            base_type if is_long(base_type) => "BigInt(0)",
            base_type if base_type.is_scalar() && element.enum_def.is_none() => "0",
            _ => self.null,
        };
        emit!(
            code,
            "{}offset ? {value} : {default};\n",
            table_offset(field)
        );
        Ok(())
    }

    /// Write the signature of the accessor of the elements of a vector or an
    /// array, and return the expression for the element at `index`.
    fn gen_element_accessor(
        &self,
        def: &StructDef,
        field: &FieldDef,
        index: &str,
        code: &mut String,
        imports: &mut Imports,
    ) -> Result<String, CodeGenError> {
        let null = self.null;
        let element = field.ty.vector_type();
        let method = self.namer.method(field);
        let ty = self.gen_type_name(imports, &def.def.namespace, &element, false, false)?;
        match element.base_type {
            BaseType::Union => {
                let ty = Self::union_generic_type(self.type_enum(&element)?);
                emit!(code, "{method}(index: number, obj:{ty}):{ty}|{null} {{\n");
                self.gen_getter(&element, &format!("(obj, {index})"))
            }
            BaseType::Struct => {
                emit!(code, "{method}(index: number, obj?:{ty}):{ty}|{null} {{\n");
                let position = if self.idl.is_struct(&element) {
                    index.to_string()
                } else {
                    format!("this.bb!.__indirect({index})")
                };
                let new = self.namer.type_(&ty);
                Ok(format!("(obj || new {new}()).__init({position}, this.bb!)"))
            }
            BaseType::String => {
                emit!(
                    code,
                    "{method}(index: number):string\n\
                     {method}(index: number,optionalEncoding:flatbuffers.Encoding):{ty}\n\
                     {method}(index: number,optionalEncoding?:any):{ty}|{null} {{\n"
                );
                self.gen_getter(&element, &format!("({index}, optionalEncoding)"))
            }
            _ => {
                emit!(code, "{method}(index: number):{ty}|{null} {{\n");
                self.gen_getter(&element, &format!("({index})"))
            }
        }
    }

    fn gen_mutator(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
        imports: &mut Imports,
    ) -> Done {
        let ty = self.gen_type_name(imports, &def.def.namespace, &field.ty, true, false)?;
        emit!(code, "mutate_{}(value:{ty}):boolean {{\n", field.def.name);
        let position = if def.fixed {
            field.offset.to_string()
        } else {
            emit!(
                code,
                "  const offset = this.bb!.__offset(this.bb_pos, {});\n\n  \
                 if (offset === 0) {{\n    return false;\n  }}\n\n",
                field.offset
            );
            "offset".to_string()
        };
        let plus = if field.ty.base_type.is_bool() {
            "+"
        } else {
            ""
        };
        emit!(
            code,
            "  this.bb!.{}(this.bb_pos + {position}, {plus}value);\n  return true;\n}}\n\n",
            self.namer.method2("write", self.gen_type(&field.ty))
        );
        Ok(())
    }

    fn gen_vector_helpers(&self, field: &FieldDef, code: &mut String) {
        let null = self.null;
        let offset = table_offset(field);
        emit!(
            code,
            "{}():number {{\n{offset}offset ? this.bb!.__vector_len(this.bb_pos + offset) \
             : 0;\n}}\n\n",
            self.namer.method2(field, "Length")
        );

        let element = field.ty.vector_type();
        if !element.base_type.is_scalar() || is_long(self.stored_type(&element).base_type) {
            return;
        }
        let method = self.namer.method2(field, "Array");
        let array = format!("{}Array", self.gen_type(&element));
        let value = format!(
            "new {array}(this.bb!.bytes().buffer, this.bb!.bytes().byteOffset + \
             this.bb!.__vector(this.bb_pos + offset), \
             this.bb!.__vector_len(this.bb_pos + offset))"
        );
        if field.is_required() {
            emit!(code, "{method}():{array} {{\n{offset}{value};\n}}\n\n");
        } else if has_default_value(field) {
            emit!(
                code,
                "{method}():{array} {{\n{offset}offset ? {value} : new {array}();\n}}\n\n"
            );
        } else {
            // Upstream always has `null` here, which does not compile with
            // --ts-undefined-for-optionals.
            emit!(
                code,
                "{method}():{array}|{null} {{\n{offset}offset ? {value} : {null};\n}}\n\n"
            );
        }
    }

    /// The arguments for all numbers in a struct, upstream `GenStructArgs`.
    fn gen_struct_arguments(
        &self,
        owner: &StructDef,
        def: &StructDef,
        prefix: &str,
        arguments: &mut String,
        imports: &mut Imports,
    ) -> Done {
        for field in &def.fields {
            let name = &field.def.name;
            if self.idl.is_struct(&field.ty) {
                let nested = self.type_struct(&field.ty)?;
                let prefix = format!("{prefix}{name}_");
                self.gen_struct_arguments(owner, nested, &prefix, arguments, imports)?;
            } else {
                let namespace = &owner.def.namespace;
                let ty = self.gen_type_name(imports, namespace, &field.ty, true, false)?;
                emit!(arguments, ", {prefix}{name}: {ty}");
            }
        }
        Ok(())
    }

    /// Upstream `GenStructBody`: write the fields from the last to the first.
    fn gen_struct_body(&self, def: &StructDef, prefix: &str, code: &mut String) -> Done {
        emit!(
            code,
            "  builder.prep({}, {});\n",
            def.minalign,
            def.bytesize
        );
        for field in def.fields.iter().rev() {
            if field.padding > 0 {
                emit!(code, "  builder.pad({});\n", field.padding);
            }
            let name = if prefix.is_empty() {
                field.def.name.clone()
            } else {
                format!("{prefix}_{}", field.def.name)
            };
            if self.idl.is_struct(&field.ty) {
                self.gen_struct_body(self.type_struct(&field.ty)?, &name, code)?;
                continue;
            }
            let method = self.gen_write_method(&field.ty);
            match field.ty.base_type {
                BaseType::Array => self.gen_array_body(&field.ty, &name, code)?,
                BaseType::Bool => {
                    emit!(code, "  builder.write{method}(Number(Boolean({name})));\n");
                }
                base_type if is_long(base_type) => {
                    emit!(code, "  builder.write{method}(BigInt({name} ?? 0));\n");
                }
                _ => emit!(code, "  builder.write{method}({name});\n"),
            }
        }
        Ok(())
    }

    fn gen_array_body(&self, ty: &Type, name: &str, code: &mut String) -> Done {
        let last = ty.fixed_length.saturating_sub(1);
        emit!(code, "\n  for (let i = {last}; i >= 0; --i) {{\n");
        if ty.element == BaseType::Struct {
            let element = self.type_struct(ty)?;
            emit!(code, "    const item = {name}?.[i];\n\n");
            if self.idl.opts.generate_object_based_api {
                emit!(
                    code,
                    "    if (item instanceof {}) {{\n      item.pack(builder);\n      \
                     continue;\n    }}\n\n",
                    self.struct_name(element, true)
                );
            }
            let class = element.name();
            let mut members = Vec::new();
            self.struct_members(element, "item", false, &mut members)?;
            emit!(
                code,
                "    {class}.create{class}(builder,\n    {}\n    );\n  }}\n\n",
                members.join(",\n    ")
            );
            return Ok(());
        }
        let method = self.gen_write_method(&ty.vector_type());
        let value = format!("({name}?.[i] ?? 0)");
        if is_long(ty.element) {
            emit!(code, "    builder.write{method}(BigInt{value});\n  }}\n\n");
        } else {
            let plus = if ty.element.is_bool() { "+" } else { "" };
            emit!(
                code,
                "    builder.write{method}({plus}{value});\n\n  }}\n\n"
            );
        }
        Ok(())
    }

    /// The values of all numbers in a struct object, upstream
    /// `GenStructMemberValueTS`.
    pub(super) fn struct_members(
        &self,
        def: &StructDef,
        prefix: &str,
        null_check: bool,
        members: &mut Vec<String>,
    ) -> Done {
        let dot = if prefix == "this" { "." } else { "?." };
        for field in &def.fields {
            let member = format!("{prefix}{dot}{}", self.namer.method(field));
            if self.idl.is_struct(&field.ty) {
                self.struct_members(self.type_struct(&field.ty)?, &member, true, members)?;
            } else if null_check {
                let default = match field.ty.base_type {
                    BaseType::Bool => "false",
                    BaseType::Long | BaseType::ULong => "BigInt(0)",
                    BaseType::Array => "[]",
                    _ => "0",
                };
                members.push(format!("({member} ?? {default})"));
            } else {
                members.push(member);
            }
        }
        Ok(())
    }

    /// The static methods that build a table.
    fn gen_table_builder(
        &self,
        def: &StructDef,
        id: TypeId,
        name: &str,
        code: &mut String,
        imports: &mut Imports,
    ) -> Done {
        let prefixed = def.name();
        emit!(
            code,
            "static start{prefixed}(builder:flatbuffers.Builder) {{\n  \
             builder.startObject({});\n}}\n\n",
            def.fields.len()
        );
        for (slot, field) in def.fields.iter().enumerate() {
            if !field.deprecated {
                self.gen_add_method(def, slot, field, code, imports)?;
            }
        }
        emit!(
            code,
            "static end{prefixed}(builder:flatbuffers.Builder):flatbuffers.Offset {{\n  \
             const offset = builder.endObject();\n"
        );
        let used = || def.fields.iter().filter(|field| !field.deprecated);
        for field in used().filter(|field| field.is_required()) {
            emit!(
                code,
                "  builder.requiredField(offset, {}) // {}\n",
                field.offset,
                field.def.name
            );
        }
        code.push_str("  return offset;\n}\n\n");

        if self.is_root(id) {
            self.gen_finisher(def, false, code);
            self.gen_finisher(def, true, code);
        }

        if can_create_factory_method(def) {
            emit!(code, "static create{prefixed}(builder:flatbuffers.Builder");
            for field in used() {
                let ty = self.argument_type(def, field, true, imports)?;
                emit!(code, ", {}:{ty}", self.argument_name(field));
            }
            emit!(
                code,
                "):flatbuffers.Offset {{\n  {name}.start{prefixed}(builder);\n"
            );
            for field in used() {
                let argument = self.argument_name(field);
                if field.is_scalar_optional() {
                    emit!(code, "  if ({argument} !== {})\n  ", self.null);
                }
                emit!(
                    code,
                    "  {name}.{}(builder, {argument});\n",
                    self.namer.method2("add", field)
                );
            }
            emit!(code, "  return {name}.end{prefixed}(builder);\n}}\n");
        }
        Ok(())
    }

    fn gen_finisher(&self, def: &StructDef, size_prefixed: bool, code: &mut String) {
        let prefix = if size_prefixed { "SizePrefixed" } else { "" };
        let identifier = &self.idl.file_identifier;
        emit!(
            code,
            "static finish{prefix}{}Buffer(builder:flatbuffers.Builder, \
             offset:flatbuffers.Offset) {{\n  builder.finish(offset",
            def.name()
        );
        if !identifier.is_empty() {
            emit!(code, ", {}", single_quoted(identifier));
        } else if size_prefixed {
            code.push_str(", undefined");
        }
        if size_prefixed {
            code.push_str(", true");
        }
        code.push_str(");\n}\n\n");
    }

    fn gen_add_method(
        &self,
        def: &StructDef,
        slot: usize,
        field: &FieldDef,
        code: &mut String,
        imports: &mut Imports,
    ) -> Done {
        let argument = self.argument_name(field);
        let plus = if field.ty.base_type.is_bool() {
            "+"
        } else {
            ""
        };
        let ty = self.argument_type(def, field, false, imports)?;
        let default = if !field.is_scalar() {
            "0".to_string()
        } else if has_null_default(field) {
            // The type of the runtime has no `undefined`, which upstream writes
            // with --ts-undefined-for-optionals.
            "null".to_string()
        } else {
            plus.to_string() + &self.gen_default_value(field, def.fixed, imports)?
        };
        emit!(
            code,
            "static {}(builder:flatbuffers.Builder, {argument}:{ty}) {{\n  \
             builder.addField{}({slot}, {plus}{argument}, {default});\n}}\n\n",
            self.namer.method2("add", field),
            self.gen_write_method(&field.ty)
        );
        if field.ty.is_vector() {
            self.gen_vector_builder(def, field, code, imports)?;
        }
        Ok(())
    }

    fn gen_vector_builder(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
        imports: &mut Imports,
    ) -> Done {
        let element = field.ty.vector_type();
        let stored = self.stored_type(&element);
        let alignment = self.idl.inline_alignment(&stored);
        let size = self.idl.inline_size(&stored);

        if !self.idl.is_struct(&element) {
            let begin = format!(
                "static {}(builder:flatbuffers.Builder, data:",
                self.namer.method3("create", field, "Vector")
            );
            let end = "):flatbuffers.Offset";
            let namespace = &def.def.namespace;
            let mut ty = self.gen_type_name(imports, namespace, &element, true, false)? + "[]";
            if ty == "number[]" {
                ty = format!("number[]|{}Array", self.gen_type(&element));
                if ty != "number[]|Uint8Array" {
                    emit!(
                        code,
                        "{begin}{ty}{end};\n/**\n * @deprecated This Uint8Array overload will \
                         be removed in the future.\n */\n{begin}number[]|Uint8Array{end};\n"
                    );
                    ty.push_str("|Uint8Array");
                }
            }
            let plus = if element.base_type.is_bool() { "+" } else { "" };
            emit!(
                code,
                "{begin}{ty}{end} {{\n  \
                 builder.startVector({size}, data.length, {alignment});\n  \
                 for (let i = data.length - 1; i >= 0; i--) {{\n    \
                 builder.add{}({plus}data[i]!);\n  }}\n  return builder.endVector();\n}}\n\n",
                self.gen_write_method(&element)
            );
        }
        emit!(
            code,
            "static {}(builder:flatbuffers.Builder, numElems:number) {{\n  \
             builder.startVector({size}, numElems, {alignment});\n}}\n\n",
            self.namer.method3("start", field, "Vector")
        );
        Ok(())
    }

    /// Upstream `GetArgType`.
    fn argument_type(
        &self,
        def: &StructDef,
        field: &FieldDef,
        allow_null: bool,
        imports: &mut Imports,
    ) -> Result<String, CodeGenError> {
        let allow_null = allow_null && field.is_optional();
        self.gen_type_name(imports, &def.def.namespace, &field.ty, true, allow_null)
    }

    /// Upstream `GetArgName`.
    fn argument_name(&self, field: &FieldDef) -> String {
        let name = self.namer.variable(field);
        if field.is_scalar() {
            name
        } else {
            name + "Offset"
        }
    }
}

/// A literal with the file identifier. Upstream does not escape it.
fn single_quoted(text: &str) -> String {
    let escaped = super::super::base::escape_string(text);
    let inner = escaped[1..escaped.len() - 1].replace("\\\"", "\"");
    format!("'{}'", inner.replace('\'', "\\'"))
}
