//! Accessors and builders of enums, structs and tables.

use super::super::base::gen_comment;
use super::super::model::{BaseType, EnumDef, FieldDef, StructDef, Type};
use super::{
    indents, nested_struct, unsupported, Generator, ImportMap, COMMENT, FLOAT_CONSTANTS, INDENT,
};
use crate::codegen::CodeGenError;

/// How the arguments of a struct constructor are written.
#[derive(Clone, Copy)]
pub(super) enum StructArgs {
    /// Parameters `outer_inner`.
    Parameters,
    /// Members `self.outer.inner`.
    Members,
}

/// The test for the presence of a field, and the line break after it.
fn offset_prefix(field: &FieldDef) -> String {
    format!("{}\n", offset_condition(field))
}

fn offset_condition(field: &FieldDef) -> String {
    format!(
        "\n        o = flatbuffers.number_types.UOffsetTFlags.py_type(self._tab.Offset({}))\n        if o != 0:",
        field.offset
    )
}

impl Generator<'_> {
    pub(super) fn gen_enum(&self, def: &EnumDef, code: &mut String) {
        gen_comment(&def.def.doc_comment, code, &COMMENT, "");
        code.push_str(&format!("class {}(object):\n", self.namer.type_(def)));
        for val in &def.vals {
            gen_comment(&val.doc_comment, code, &COMMENT, INDENT);
            code.push_str(&format!(
                "    {} = {}\n",
                self.namer.variant(val),
                def.value_text(val)
            ));
        }
    }

    /// Generate the class of a struct or table, and its builder functions.
    pub(super) fn gen_struct(
        &self,
        def: &StructDef,
        code: &mut String,
        imports: &mut ImportMap,
    ) -> Result<(), CodeGenError> {
        let typing = self.idl.opts.python_typing;
        let name = self.namer.type_(def);
        gen_comment(&def.def.doc_comment, code, &COMMENT, "");
        code.push_str(&format!(
            "class {name}(object):\n    __slots__ = ['_tab']\n\n"
        ));
        if def.fixed {
            let result = if typing { " -> int" } else { "" };
            code.push_str(&format!(
                "    @classmethod\n    def SizeOf(cls){result}:\n        return {}\n\n",
                def.bytesize
            ));
        } else {
            self.new_root_type_from_buffer(&name, code);
            if !self.idl.file_identifier.is_empty() {
                self.gen_has_file_identifier(&name, code);
            }
        }
        let parameters = if typing {
            "buf: bytes, pos: int"
        } else {
            "buf, pos"
        };
        code.push_str(&format!(
            "    # {name}\n    def Init(self, {parameters}):\n        self._tab = flatbuffers.table.Table(buf, pos)\n\n"
        ));
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            self.gen_struct_accessor(def, field, code, imports)?;
        }
        if def.fixed {
            self.gen_struct_builder(def, code)
        } else {
            self.gen_table_builders(def, code, imports)
        }
    }

    fn new_root_type_from_buffer(&self, name: &str, code: &mut String) {
        let offset = if self.idl.opts.python_typing {
            "offset: int = 0"
        } else {
            "offset=0"
        };
        code.push_str(&format!(
            "    @classmethod\n    def GetRootAs(cls, buf, {offset}):\n        n = flatbuffers.encode.Get(flatbuffers.packer.uoffset, buf, offset)\n        x = {name}()\n        x.Init(buf, n + offset)\n        return x\n\n"
        ));
        if !self.idl.opts.python_no_type_prefix_suffix {
            code.push_str(&format!(
                "    @classmethod\n    def GetRootAs{name}(cls, buf, offset=0):\n        \"\"\"This method is deprecated. Please switch to GetRootAs.\"\"\"\n        return cls.GetRootAs(buf, offset)\n"
            ));
        }
    }

    fn gen_has_file_identifier(&self, name: &str, code: &mut String) {
        // Upstream converts signed bytes to `int`.
        let escaped: String = self
            .idl
            .file_identifier
            .bytes()
            .map(|byte| format!("\\x{:02X}", i32::from(byte as i8)))
            .collect();
        code.push_str(&format!(
            "    @classmethod\n    def {name}BufferHasIdentifier(cls, buf, offset, size_prefixed=False):\n        return flatbuffers.util.BufferHasIdentifier(buf, offset, b\"{escaped}\", size_prefixed=size_prefixed)\n\n"
        ));
    }

    /// The start of a method, up to and including its name.
    fn receiver(&self, def: &StructDef, field: &FieldDef) -> String {
        format!(
            "    # {}\n    def {}",
            self.namer.type_(def),
            self.namer.method(field)
        )
    }

    fn gen_struct_accessor(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
        imports: &mut ImportMap,
    ) -> Result<(), CodeGenError> {
        gen_comment(&field.def.doc_comment, code, &COMMENT, INDENT);
        let ty = &field.ty;
        match ty.base_type {
            base_type if base_type.is_scalar() => {
                if def.fixed {
                    self.scalar_field_of_struct(def, field, code);
                } else {
                    self.scalar_field_of_table(def, field, code)?;
                }
            }
            BaseType::Struct if def.fixed => {
                if self.idl.opts.generate_object_based_api {
                    imports.insert(self.import_entry(field)?);
                }
                self.import_object_of(field, imports)?;
                code.push_str(&format!(
                    "{}(self, obj):\n        obj.Init(self._tab.Bytes, self._tab.Pos + {})\n        return obj\n\n",
                    self.receiver(def, field),
                    field.offset
                ));
            }
            BaseType::Struct => self.struct_field_of_table(def, field, code, imports)?,
            BaseType::String => self.string_field(def, field, code, imports),
            BaseType::Vector if ty.element == BaseType::Struct => {
                self.member_of_vector_of_struct(def, field, code, imports)?;
            }
            BaseType::Array if ty.element == BaseType::Struct => {
                self.array_of_struct(def, field, code, imports)?;
            }
            BaseType::Vector | BaseType::Array => {
                if ty.is_array() {
                    self.array_of_non_struct(def, field, code);
                } else {
                    self.member_of_vector_of_non_struct(def, field, code);
                }
                if self.idl.opts.python_gen_numpy {
                    self.vector_as_numpy(def, field, code);
                }
                self.vector_as_nested_flatbuffer(def, field, code, imports)?;
            }
            BaseType::Union => self.union_field(def, field, code, imports)?,
            _ => return Err(unsupported(&field.def, "unsupported field type")),
        }
        if ty.is_series() {
            self.vector_len(def, field, code);
            self.vector_is_none(def, field, code);
        }
        Ok(())
    }

    fn vector_len(&self, def: &StructDef, field: &FieldDef, code: &mut String) {
        let result = if self.idl.opts.python_typing {
            " -> int"
        } else {
            ""
        };
        code.push_str(&format!(
            "{}Length(self){result}:",
            self.receiver(def, field)
        ));
        if field.ty.is_array() {
            code.push_str(&format!("\n        return {}\n\n", field.ty.fixed_length));
        } else {
            code.push_str(&format!(
                "{}\n            return self._tab.VectorLen(o)\n        return 0\n\n",
                offset_condition(field)
            ));
        }
    }

    fn vector_is_none(&self, def: &StructDef, field: &FieldDef, code: &mut String) {
        let result = if self.idl.opts.python_typing {
            " -> bool"
        } else {
            ""
        };
        code.push_str(&format!(
            "{}IsNone(self){result}:",
            self.receiver(def, field)
        ));
        if field.ty.is_array() {
            code.push_str("\n        return False\n\n");
        } else {
            code.push_str(&format!(
                "\n        o = flatbuffers.number_types.UOffsetTFlags.py_type(self._tab.Offset({}))\n        return o == 0\n\n",
                field.offset
            ));
        }
    }

    fn scalar_field_of_struct(&self, def: &StructDef, field: &FieldDef, code: &mut String) {
        code.push_str(&format!(
            "{}(self): return {}self._tab.Pos + flatbuffers.number_types.UOffsetTFlags.py_type({}))\n",
            self.receiver(def, field),
            self.getter(&field.ty),
            field.offset
        ));
    }

    fn scalar_field_of_table(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let mut getter = format!("{}o + self._tab.Pos)", self.getter(&field.ty));
        if field.ty.base_type.is_bool() {
            getter = format!("bool({getter})");
        }
        code.push_str(&format!(
            "{}(self):{}            return {getter}\n        return {}\n\n",
            self.receiver(def, field),
            offset_prefix(field),
            self.default_value(field)?
        ));
        Ok(())
    }

    /// The import of the type that a field or its elements refer to.
    fn import_entry(&self, field: &FieldDef) -> Result<(String, String), CodeGenError> {
        let target = self.target(&field.def, &field.ty)?;
        Ok((self.module_for(&target.def), target.name().to_string()))
    }

    /// With the object API, import the object class of the type that a field or
    /// its elements refer to.
    fn import_object_of(
        &self,
        field: &FieldDef,
        imports: &mut ImportMap,
    ) -> Result<(), CodeGenError> {
        if self.idl.opts.generate_object_based_api {
            self.import_object(self.target(&field.def, &field.ty)?, imports);
        }
        Ok(())
    }

    /// Whether functions import the types that they use.
    fn has_local_imports(&self) -> bool {
        self.idl.opts.include_dependence_headers && !self.idl.opts.python_typing
    }

    fn array_of_struct(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
        imports: &mut ImportMap,
    ) -> Result<(), CodeGenError> {
        let (module, name) = self.import_entry(field)?;
        code.push_str(&self.receiver(def, field));
        if self.idl.opts.python_typing {
            code.push_str(&format!("(self, i: int) -> '{name}':"));
            imports.insert((module.clone(), name.clone()));
        } else {
            code.push_str("(self, i):");
        }
        self.import_object_of(field, imports)?;
        if self.has_local_imports() {
            code.push_str(&format!("\n        from {module} import {name}\n"));
        }
        code.push_str(&format!(
            "\n        obj = {name}()\n        obj.Init(self._tab.Bytes, self._tab.Pos + {} + i * {})\n        return obj\n\n",
            field.offset,
            self.idl.inline_size(&field.ty.vector_type())
        ));
        Ok(())
    }

    fn array_of_non_struct(&self, def: &StructDef, field: &FieldDef, code: &mut String) {
        let method = self.namer.method(field);
        let getter = self.getter(&field.ty.vector_type());
        let element = |index: &str| {
            format!(
                "{getter}self._tab.Pos + flatbuffers.number_types.UOffsetTFlags.py_type({} + {index} * {}))",
                field.offset,
                self.idl.inline_size(&field.ty.vector_type())
            )
        };
        code.push_str(&format!(
            "{}(self, j = None):\n        if j is None:\n            return [{} for i in range(self.{method}Length())]\n        elif j >= 0 and j < self.{method}Length():\n            return {}\n        else:\n            return None\n\n",
            self.receiver(def, field),
            element("i"),
            element("j")
        ));
    }

    fn struct_field_of_table(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
        imports: &mut ImportMap,
    ) -> Result<(), CodeGenError> {
        let (module, name) = self.import_entry(field)?;
        code.push_str(&format!("{}(self)", self.receiver(def, field)));
        if self.idl.opts.python_typing {
            code.push_str(&format!(" -> Optional['{name}']"));
            imports.insert(typing("Optional"));
            imports.insert((module.clone(), name.clone()));
        }
        self.import_object_of(field, imports)?;
        code.push_str(&format!(":{}", offset_prefix(field)));
        code.push_str(if self.idl.is_struct(&field.ty) {
            "            x = o + self._tab.Pos\n"
        } else {
            "            x = self._tab.Indirect(o + self._tab.Pos)\n"
        });
        self.return_object(&module, &name, code);
        Ok(())
    }

    /// The end of a method that returns the object at `x`.
    fn return_object(&self, module: &str, name: &str, code: &mut String) {
        if self.has_local_imports() {
            code.push_str(&format!("            from {module} import {name}\n"));
        }
        code.push_str(&format!(
            "            obj = {name}()\n            obj.Init(self._tab.Bytes, x)\n            return obj\n        return None\n\n"
        ));
    }

    fn string_field(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
        imports: &mut ImportMap,
    ) {
        let result = if self.idl.opts.python_typing {
            imports.insert(typing("Optional"));
            " -> Optional[str]"
        } else {
            ""
        };
        code.push_str(&format!(
            "{}(self){result}:{}            return {}o + self._tab.Pos)\n        return None\n\n",
            self.receiver(def, field),
            offset_prefix(field),
            self.getter(&field.ty)
        ));
    }

    fn union_field(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
        imports: &mut ImportMap,
    ) -> Result<(), CodeGenError> {
        code.push_str(&format!("{}(self)", self.receiver(def, field)));
        if self.idl.opts.python_typing {
            code.push_str(" -> Optional[flatbuffers.table.Table]");
            imports.insert(typing("Optional"));
            imports.insert(("flatbuffers.table".to_string(), "Table".to_string()));
        }
        if self.idl.opts.generate_object_based_api {
            let union_def = self
                .idl
                .type_enum(&field.ty)
                .ok_or_else(|| unsupported(&field.def, "the union is missing"))?;
            imports.insert((
                self.module_for(&union_def.def),
                format!("{}Creator", self.namer.function(union_def)),
            ));
            self.import_union_objects(union_def, imports)?;
        }
        code.push_str(&format!(":{}", offset_prefix(field)));
        if !self.idl.opts.python_typing {
            code.push_str("            from flatbuffers.table import Table\n");
        }
        code.push_str(&format!(
            "            obj = Table(bytearray(), 0)\n            {}obj, o)\n            return obj\n        return None\n\n",
            self.getter(&field.ty)
        ));
        Ok(())
    }

    fn member_of_vector_of_struct(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
        imports: &mut ImportMap,
    ) -> Result<(), CodeGenError> {
        let (module, name) = self.import_entry(field)?;
        let element = field.ty.vector_type();
        code.push_str(&self.receiver(def, field));
        if self.idl.opts.python_typing {
            code.push_str(&format!("(self, j: int) -> Optional['{name}']"));
            imports.insert(typing("Optional"));
            imports.insert((module.clone(), name.clone()));
        } else {
            code.push_str("(self, j)");
        }
        self.import_object_of(field, imports)?;
        code.push_str(&format!(
            ":{}            x = self._tab.Vector(o)\n            x += flatbuffers.number_types.UOffsetTFlags.py_type(j) * {}\n",
            offset_prefix(field),
            self.idl.inline_size(&element)
        ));
        if !self.idl.is_struct(&element) {
            code.push_str("            x = self._tab.Indirect(x)\n");
        }
        self.return_object(&module, &name, code);
        Ok(())
    }

    fn member_of_vector_of_non_struct(&self, def: &StructDef, field: &FieldDef, code: &mut String) {
        let element = field.ty.vector_type();
        let parameter = if self.idl.opts.python_typing {
            "j: int"
        } else {
            "j"
        };
        let default = if element.is_string() { "\"\"" } else { "0" };
        code.push_str(&format!(
            "{}(self, {parameter}):{}            a = self._tab.Vector(o)\n            return {}a + flatbuffers.number_types.UOffsetTFlags.py_type(j * {}))\n        return {default}\n\n",
            self.receiver(def, field),
            offset_prefix(field),
            self.getter(&field.ty),
            self.idl.inline_size(&element)
        ));
    }

    /// Return all elements at once, which is faster. NumPy has scalars only.
    fn vector_as_numpy(&self, def: &StructDef, field: &FieldDef, code: &mut String) {
        if !field.ty.element.is_scalar() {
            return;
        }
        let flags = self.namer.method(&self.type_get(&field.ty));
        code.push_str(&format!("{}AsNumpy(self):", self.receiver(def, field)));
        if field.ty.is_array() {
            code.push_str(&format!(
                "\n        return self._tab.GetArrayAsNumpy(flatbuffers.number_types.{flags}Flags, self._tab.Pos + {}, self.{}Length())\n\n",
                field.offset,
                self.namer.method(field)
            ));
        } else {
            code.push_str(&format!(
                "{}\n            return self._tab.GetVectorAsNumpy(flatbuffers.number_types.{flags}Flags, o)\n        return 0\n\n",
                offset_condition(field)
            ));
        }
    }

    fn vector_as_nested_flatbuffer(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
        imports: &mut ImportMap,
    ) -> Result<(), CodeGenError> {
        if !field.def.attributes.has("nested_flatbuffer") {
            return Ok(());
        }
        let nested = nested_struct(self.idl, &self.namer, field)
            .ok_or_else(|| unsupported(&field.def, "the nested table is missing"))?;
        let module = self.module_for(&nested.def);
        let name = self.namer.type_(nested);
        code.push_str(&format!("{}NestedRoot(self)", self.receiver(def, field)));
        if self.idl.opts.python_typing {
            code.push_str(&format!(" -> Union[{name}, int]"));
            imports.insert(typing("Union"));
            imports.insert((module.clone(), name.clone()));
        }
        code.push_str(&format!(":{}", offset_prefix(field)));
        // A type of the same file needs no import.
        if !self.idl.opts.python_typing && !module.starts_with('.') {
            code.push_str(&format!("            from {module} import {name}\n"));
        }
        code.push_str(&format!(
            "            return {name}.GetRootAs(self._tab.Bytes, self._tab.Vector(o))\n        return 0\n\n"
        ));
        Ok(())
    }

    // Builders of structs.

    fn gen_struct_builder(&self, def: &StructDef, code: &mut String) -> Result<(), CodeGenError> {
        code.push_str(&format!("\ndef Create{}(builder", self.namer.function(def)));
        self.struct_builder_args(def, "", StructArgs::Parameters, code)?;
        code.push_str("):\n");
        self.struct_builder_body(def, "", 0, code)?;
        code.push_str("    return builder.Offset()\n");
        Ok(())
    }

    /// The arguments of a constructor, with those of nested structs in place.
    pub(super) fn struct_builder_args(
        &self,
        def: &StructDef,
        prefix: &str,
        args: StructArgs,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        for field in &def.fields {
            let name = self.namer.field(field);
            if self.is_struct_or_array_of_it(&field.ty) {
                let separator = match args {
                    StructArgs::Parameters => "_",
                    StructArgs::Members => ".",
                };
                let nested = self.target(&field.def, &field.ty)?;
                let prefix = format!("{prefix}{name}{separator}");
                self.struct_builder_args(nested, &prefix, args, code)?;
            } else {
                code.push_str(&format!(", {prefix}{name}"));
            }
        }
        Ok(())
    }

    fn is_struct_or_array_of_it(&self, ty: &Type) -> bool {
        let single = if ty.is_array() { ty.vector_type() } else { *ty };
        self.idl.is_struct(&single)
    }

    /// Write the fields from the last to the first. `level` is the number of
    /// loops around the code.
    fn struct_builder_body(
        &self,
        def: &StructDef,
        prefix: &str,
        level: usize,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let indent = INDENT.repeat(level + 1);
        code.push_str(&format!(
            "{indent}builder.Prep({}, {})\n",
            def.minalign, def.bytesize
        ));
        for field in def.fields.iter().rev() {
            let ty = &field.ty;
            if field.padding != 0 {
                code.push_str(&format!("{indent}builder.Pad({})\n", field.padding));
            }
            if ty.is_array() {
                code.push_str(&format!(
                    "{indent}for _idx{level} in range({} , 0, -1):\n",
                    ty.fixed_length
                ));
            }
            let level = level + usize::from(ty.is_array());
            if self.is_struct_or_array_of_it(ty) {
                let nested = self.target(&field.def, ty)?;
                let prefix = format!("{prefix}{}_", self.namer.field(field));
                self.struct_builder_body(nested, &prefix, level, code)?;
                continue;
            }
            let indexes: String = (0..level).map(|i| format!("[_idx{i}-1]")).collect();
            code.push_str(&format!(
                "{}builder.Prepend{}({prefix}{}{indexes})\n",
                INDENT.repeat(level + 1),
                self.prepend_method(field),
                self.namer.variable(field)
            ));
        }
        Ok(())
    }

    // Builders of tables.

    /// The suffix of the builder method that adds a field.
    fn prepend_method(&self, field: &FieldDef) -> String {
        let ty = &field.ty;
        if ty.is_array() {
            self.namer.method(ty.element.python_type())
        } else if ty.base_type.is_scalar() {
            self.namer.method(ty.base_type.python_type())
        } else if self.idl.is_struct(ty) {
            "Struct".to_string()
        } else {
            "UOffsetTRelative".to_string()
        }
    }

    /// The type annotation of a value to add.
    fn field_annotation(&self, field: &FieldDef) -> &'static str {
        let ty = &field.ty;
        if !ty.base_type.is_scalar() {
            if self.idl.is_struct(ty) {
                "Any"
            } else {
                "int"
            }
        } else if ty.base_type.is_float() {
            "float"
        } else if ty.base_type.is_bool() {
            "bool"
        } else {
            "int"
        }
    }

    fn gen_table_builders(
        &self,
        def: &StructDef,
        code: &mut String,
        imports: &mut ImportMap,
    ) -> Result<(), CodeGenError> {
        let opts = self.idl.opts;
        let name = self.namer.type_(def);
        let prefix = if opts.python_no_type_prefix_suffix {
            ""
        } else {
            &name
        };
        // Files with a single type also have functions without its name.
        let has_short_names = !opts.one_file && !opts.python_no_type_prefix_suffix;
        let builder = if opts.python_typing {
            "builder: flatbuffers.Builder"
        } else {
            "builder"
        };

        code.push_str(&format!(
            "def {prefix}Start({builder}):\n    builder.StartObject({})\n\n",
            def.fields.len()
        ));
        if has_short_names {
            code.push_str(&format!(
                "def Start({builder}):\n    {name}Start(builder)\n\n"
            ));
        }
        for (slot, field) in def.fields.iter().enumerate() {
            if field.deprecated {
                continue;
            }
            self.build_field_of_table(&name, prefix, field, slot, code)?;
            if field.ty.is_vector() {
                self.build_vector_of_table(&name, prefix, field, code);
                self.build_vector_from_iterable(prefix, field, code, imports);
                self.build_vector_of_table_from_bytes(&name, field, code);
            }
        }
        let result = if opts.python_typing { " -> int" } else { "" };
        code.push_str(&format!(
            "def {prefix}End({builder}){result}:\n    return builder.EndObject()\n\n"
        ));
        if has_short_names {
            code.push_str(&format!(
                "def End({builder}){result}:\n    return {name}End(builder)\n"
            ));
        }
        Ok(())
    }

    fn build_field_of_table(
        &self,
        name: &str,
        prefix: &str,
        field: &FieldDef,
        slot: usize,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let opts = self.idl.opts;
        let variable = self.namer.variable(field);
        let method = self.namer.method(field);
        let parameters = if opts.python_typing {
            format!(
                "builder: flatbuffers.Builder, {variable}: {}",
                self.field_annotation(field)
            )
        } else {
            format!("builder, {variable}")
        };
        let value = if field.is_scalar() {
            variable.clone()
        } else {
            format!("flatbuffers.number_types.UOffsetTFlags.py_type({variable})")
        };
        let default = if field.is_scalar_optional() {
            "None".to_string()
        } else if field.ty.base_type.is_float() {
            FLOAT_CONSTANTS.generate(field)?
        } else {
            field.constant.clone()
        };
        code.push_str(&format!(
            "def {prefix}Add{method}({parameters}):\n    builder.Prepend{}Slot({slot}, {value}, {default})\n\n",
            self.prepend_method(field)
        ));
        if !opts.one_file && !opts.python_no_type_prefix_suffix {
            code.push_str(&format!(
                "def Add{method}({parameters}):\n    {name}Add{method}(builder, {variable})\n\n"
            ));
        }
        Ok(())
    }

    fn build_vector_of_table(&self, name: &str, prefix: &str, field: &FieldDef, code: &mut String) {
        let opts = self.idl.opts;
        let method = self.namer.method(field);
        let signature = if opts.python_typing {
            "Vector(builder, numElems: int) -> int:"
        } else {
            "Vector(builder, numElems):"
        };
        let element = field.ty.vector_type();
        code.push_str(&format!(
            "def {prefix}Start{method}{signature}\n    return builder.StartVector({}, numElems, {})\n\n",
            self.idl.inline_size(&element),
            self.idl.inline_alignment(&element)
        ));
        if !opts.one_file && !opts.python_no_type_prefix_suffix {
            code.push_str(&format!(
                "def Start{method}{signature}\n    return {name}Start{method}Vector(builder, numElems)\n\n"
            ));
        }
    }

    /// A helper that makes a vector of anything that Python can iterate over:
    /// scalars, objects of the object API for structs, or offsets.
    fn build_vector_from_iterable(
        &self,
        prefix: &str,
        field: &FieldDef,
        code: &mut String,
        imports: &mut ImportMap,
    ) {
        let opts = self.idl.opts;
        let method = self.namer.method(field);
        let signature = if opts.python_typing {
            imports.insert(typing("Iterable"));
            "Vector(builder: flatbuffers.Builder, data: Iterable[Any]) -> int:"
        } else {
            "Vector(builder, data):"
        };
        code.push_str(&format!("def {prefix}Create{method}{signature}\n"));
        let element = field.ty.vector_type();
        let is_struct = self.idl.is_struct(&element);
        if is_struct || element.base_type.is_scalar() {
            let add = if is_struct {
                "item.Pack(builder)".to_string()
            } else {
                let kind = self.namer.method(element.base_type.python_type());
                format!("builder.Prepend{kind}(item)")
            };
            code.push_str(&format!(
                "    data = list(data)\n    builder.StartVector({}, len(data), {})\n    for item in reversed(data):\n        {add}\n    return builder.EndVector()\n\n",
                self.idl.inline_size(&element),
                self.idl.inline_alignment(&element)
            ));
        } else {
            code.push_str("    return builder.CreateVectorOfTables(data)\n\n");
        }
        if !opts.one_file && !opts.python_no_type_prefix_suffix {
            code.push_str(&format!(
                "def Create{method}{signature}\n    return {prefix}Create{method}Vector(builder, data)\n\n"
            ));
        }
    }

    /// A helper to add a buffer to a vector of bytes.
    fn build_vector_of_table_from_bytes(&self, name: &str, field: &FieldDef, code: &mut String) {
        if !field.def.attributes.has("nested_flatbuffer") {
            return;
        }
        let method = self.namer.method(field);
        let element = field.ty.vector_type();
        code.push_str(&format!(
            "def {name}Make{method}VectorFromBytes(builder, bytes):\n    builder.StartVector({}, len(bytes), {})\n    builder.head = builder.head - len(bytes)\n    builder.Bytes[builder.head : builder.head + len(bytes)] = bytes\n    return builder.EndVector()\n",
            self.idl.inline_size(&element),
            self.idl.inline_alignment(&element)
        ));
        if !self.idl.opts.one_file {
            code.push_str(&format!(
                "def Make{method}VectorFromBytes(builder, bytes):\n    return {name}Make{method}VectorFromBytes(builder, bytes)\n"
            ));
        }
    }

    // Unions.

    /// A function that makes the object of a union member.
    pub(super) fn gen_union_creator(
        &self,
        def: &EnumDef,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let union_type = self.namer.type_(def);
        code.push_str(&format!(
            "\ndef {}Creator(unionType, table):\n    from flatbuffers.table import Table\n    if not isinstance(table, Table):\n        return None",
            self.namer.function(def)
        ));
        for val in &def.vals {
            let variant = self.namer.variant(val);
            match val.union_type.base_type {
                BaseType::Struct => {
                    let target = self.target(&def.def, &val.union_type)?;
                    let mut object_type = self.namer.object_type(target);
                    code.push_str(&format!("\n    if unionType == {union_type}.{variant}:"));
                    if self.idl.opts.include_dependence_headers {
                        let module = self.module_for(&target.def);
                        code.push_str(&format!("{}import {module}", indents(2)));
                        object_type = format!("{module}.{object_type}");
                    }
                    code.push_str(&format!(
                        "\n        return {object_type}.InitFromBuf(table.Bytes, table.Pos)"
                    ));
                }
                BaseType::String => code.push_str(&format!(
                    "\n    if unionType == {union_type}().{variant}:\n        tab = Table(table.Bytes, table.Pos)\n        union = tab.String(table.Pos)\n        return union"
                )),
                _ => {}
            }
        }
        code.push_str("\n    return None\n");
        Ok(())
    }
}

fn typing(name: &str) -> (String, String) {
    ("typing".to_string(), name.to_string())
}
