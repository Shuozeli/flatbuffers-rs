//! The object API: classes with plain members that unpack and pack a buffer.

use std::collections::BTreeSet;

use super::super::model::{BaseType, FieldDef, StructDef};
use super::table::StructArgs;
use super::{indents, unsupported, Generator};
use crate::codegen::CodeGenError;

/// The type of a scalar or string in a comment.
fn builtin_type(field: &FieldDef, base_type: BaseType) -> Result<&'static str, CodeGenError> {
    if base_type.is_bool() {
        Ok("bool")
    } else if base_type.is_float() {
        Ok("float")
    } else if base_type.is_integer() {
        Ok("int")
    } else if base_type == BaseType::String {
        Ok("Optional[str]")
    } else {
        Err(unsupported(&field.def, "neither a scalar nor a string"))
    }
}

/// The builder method that adds an element of a vector.
fn prepend_element(base_type: BaseType) -> &'static str {
    match base_type {
        BaseType::Bool => "Bool",
        BaseType::Char => "Byte",
        BaseType::UChar => "Uint8",
        BaseType::Short => "Int16",
        BaseType::UShort => "Uint16",
        BaseType::Int => "Int32",
        BaseType::UInt => "Uint32",
        BaseType::Long => "Int64",
        BaseType::ULong => "Uint64",
        BaseType::Float => "Float32",
        BaseType::Double => "Float64",
        BaseType::String => "UOffsetTRelative",
        _ => "VOffsetT",
    }
}

/// The names of a field and its table in the generated code.
struct Names {
    /// Member of the object class.
    field: String,
    /// Method of the reader class.
    method: String,
    /// Variable with a reader object, or with the offset of the packed table.
    table_variable: String,
    /// The reader class.
    table: String,
}

impl Names {
    /// The method call that adds the packed field `value` to its table.
    fn add(&self, value: &str) -> String {
        format!("{}Add{}(builder, {value})", self.table, self.method)
    }
}

impl Generator<'_> {
    fn names(&self, def: &StructDef, field: &FieldDef) -> Names {
        Names {
            field: self.namer.field(field),
            method: self.namer.method(field),
            table_variable: self.namer.variable(def),
            table: self.namer.type_(def),
        }
    }

    pub(super) fn gen_struct_for_object_api(
        &self,
        def: &StructDef,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let mut imports = BTreeSet::new();
        let object_type = self.namer.object_type(def);
        let table = self.namer.type_(def);
        let variable = self.namer.variable(def);
        let mut class = format!("\nclass {object_type}(object):\n");
        self.gen_initialize(def, &mut class, &mut imports)?;
        class.push_str(&format!(
            "\n    @classmethod\n    def InitFromBuf(cls, buf, pos):\n        {variable} = {table}()\n        {variable}.Init(buf, pos)\n        return cls.InitFromObj({variable})\n"
        ));
        class.push_str(
            "\n    @classmethod\n    def InitFromPackedBuf(cls, buf, pos=0):\n        n = flatbuffers.encode.Get(flatbuffers.packer.uoffset, buf, pos)\n        return cls.InitFromBuf(buf, pos+n)\n",
        );
        class.push_str(&format!(
            "\n    @classmethod\n    def InitFromObj(cls, {variable}):\n        x = {object_type}()\n        x._UnPack({variable})\n        return x\n"
        ));
        if self.idl.opts.gen_compare {
            self.gen_compare_operator(def, &mut class);
        }
        self.gen_unpack(def, &mut class)?;
        if def.fixed {
            self.gen_pack_for_struct(def, &mut class)?;
        } else {
            self.gen_pack_for_table(def, &mut class)?;
        }

        code.push('\n');
        for import in imports {
            code.push_str(&import);
            code.push('\n');
        }
        code.push_str(&class);
        Ok(())
    }

    /// The type of an object class, for a comment, and the import it needs.
    fn object_reference(&self, target: &StructDef, imports: &mut BTreeSet<String>) -> String {
        let object_type = self.namer.object_type(target);
        if !self.idl.opts.include_dependence_headers {
            return object_type;
        }
        let module = self.module_for(&target.def);
        imports.insert(format!("import {module}"));
        format!("{module}.{object_type}")
    }

    /// The type of a member, for a comment.
    fn member_type(
        &self,
        field: &FieldDef,
        imports: &mut BTreeSet<String>,
        typing: &mut BTreeSet<&'static str>,
    ) -> Result<String, CodeGenError> {
        let ty = &field.ty;
        Ok(match ty.base_type {
            BaseType::Union => {
                typing.insert("Union");
                let union_def = self
                    .idl
                    .type_enum(ty)
                    .ok_or_else(|| unsupported(&field.def, "the union is missing"))?;
                let mut types = Vec::new();
                for val in &union_def.vals {
                    types.push(match val.union_type.base_type {
                        BaseType::Struct => {
                            let target = self.target(&field.def, &val.union_type)?;
                            format!("'{}'", self.object_reference(target, imports))
                        }
                        BaseType::String => "str".to_string(),
                        BaseType::None => "None".to_string(),
                        _ => String::new(),
                    });
                }
                if self.idl.opts.include_dependence_headers {
                    imports.insert(format!("import {}", self.module_for(&union_def.def)));
                }
                format!("Union[{}]", types.join(", "))
            }
            BaseType::Struct => {
                typing.insert("Optional");
                let target = self.target(&field.def, ty)?;
                format!("Optional[{}]", self.object_reference(target, imports))
            }
            BaseType::Vector | BaseType::Array => {
                typing.insert("List");
                let element = if ty.element == BaseType::Struct {
                    self.object_reference(self.target(&field.def, ty)?, imports)
                } else {
                    builtin_type(field, ty.element)?.to_string()
                };
                format!("Optional[List[{element}]]")
            }
            base_type => {
                let name = builtin_type(field, base_type)?;
                if field.is_scalar_optional() {
                    typing.insert("Optional");
                    format!("Optional[{name}]")
                } else {
                    name.to_string()
                }
            }
        })
    }

    fn gen_initialize(
        &self,
        def: &StructDef,
        code: &mut String,
        imports: &mut BTreeSet<String>,
    ) -> Result<(), CodeGenError> {
        let mut parameters = "\n        self,".to_string();
        let mut body = String::new();
        let mut typing = BTreeSet::new();
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            let member_type = self.member_type(field, imports, &mut typing)?;
            let name = self.namer.field(field);
            parameters.push_str(&format!(
                "\n        {name} = {},",
                self.default_value(field)?
            ));
            body.push_str(&format!(
                "\n        self.{name} = {name}  # type: {member_type}"
            ));
        }
        if body.is_empty() {
            body.push_str("\n        pass");
        }
        code.push_str(&format!(
            "\n    # {}\n    def __init__({parameters}\n    ):{body}\n",
            self.namer.object_type(def)
        ));
        if !typing.is_empty() {
            let names: Vec<&str> = typing.into_iter().collect();
            imports.insert(format!(
                "try:\n    from typing import {}\nexcept:\n    pass",
                names.join(", ")
            ));
        }
        // The module of the class itself.
        imports.remove(&format!("import {}", self.namer.namespaced_type(&def.def)));
        Ok(())
    }

    fn gen_compare_operator(&self, def: &StructDef, code: &mut String) {
        code.push_str("\n    def __eq__(self, other):\n        return type(self) == type(other)");
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            let name = self.namer.field(field);
            code.push_str(" and \\\n            ");
            if self.idl.opts.python_gen_numpy && field.ty.base_type == BaseType::Vector {
                code.push_str(&format!("np.array_equal(self.{name}, other.{name})"));
            } else {
                code.push_str(&format!("self.{name} == other.{name}"));
            }
        }
        code.push('\n');
    }

    // Unpacking.

    fn gen_unpack(&self, def: &StructDef, code: &mut String) -> Result<(), CodeGenError> {
        let variable = self.namer.variable(def);
        code.push_str(&format!(
            "\n    # {}\n    def _UnPack(self, {variable}):\n        if {variable} is None:\n            return",
            self.namer.object_type(def)
        ));
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            let names = self.names(def, field);
            match field.ty.base_type {
                BaseType::Struct => self.unpack_struct(def, field, &names, code)?,
                BaseType::Union => self.unpack_union(field, &names, code)?,
                BaseType::Array | BaseType::Vector if field.ty.element == BaseType::Struct => {
                    self.unpack_struct_vector(field, &names, code)?;
                }
                BaseType::Array | BaseType::Vector => {
                    self.unpack_scalar_vector(field, &names, code);
                }
                _ => {
                    let name = &names.field;
                    code.push_str(&format!(
                        "\n        self.{name} = {}.{}()",
                        names.table_variable, names.method
                    ));
                    if field.ty.is_string() && self.idl.opts.python_decode_obj_api_strings {
                        code.push_str(&format!(
                            "\n        if self.{name} is not None:\n            self.{name} = self.{name}.decode('utf-8')"
                        ));
                    }
                }
            }
        }
        code.push('\n');
        Ok(())
    }

    /// The reader class of a field, qualified if its module is imported.
    fn reader_type(&self, field: &FieldDef) -> Result<String, CodeGenError> {
        let target = self.target(&field.def, &field.ty)?;
        Ok(if self.idl.opts.include_dependence_headers {
            format!("{}.{}", self.module_for(&target.def), target.name())
        } else {
            target.name().to_string()
        })
    }

    fn unpack_struct(
        &self,
        def: &StructDef,
        field: &FieldDef,
        names: &Names,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let reader = self.reader_type(field)?;
        // The accessor of a struct fills in an object that it is given.
        let argument = if def.fixed {
            format!("{reader}()")
        } else {
            String::new()
        };
        let call = format!("{}.{}({argument})", names.table_variable, names.method);
        code.push_str(&format!(
            "\n        if {call} is not None:\n            self.{} = {}.InitFromObj({call})",
            names.field,
            self.namer.object_type(&reader)
        ));
        Ok(())
    }

    fn unpack_union(
        &self,
        field: &FieldDef,
        names: &Names,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let union_def = self
            .idl
            .type_enum(&field.ty)
            .ok_or_else(|| unsupported(&field.def, "the union is missing"))?;
        let mut creator = format!("{}Creator", self.namer.function(union_def));
        if self.idl.opts.include_dependence_headers {
            creator = format!("{}.{creator}", self.namer.namespaced_type(&union_def.def));
        }
        let name = &names.field;
        code.push_str(&format!(
            "\n        self.{name} = {creator}(self.{name}Type, {}.{}())",
            names.table_variable, names.method
        ));
        Ok(())
    }

    fn unpack_struct_vector(
        &self,
        field: &FieldDef,
        names: &Names,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let target = self.target(&field.def, &field.ty)?;
        let mut instance = format!("{}_", target.name());
        if let Some(first) = instance.get_mut(..1) {
            first.make_ascii_lowercase();
        }
        let object_type = self.namer.object_type(&self.reader_type(field)?);
        let name = &names.field;
        let accessor = format!("{}.{}", names.table_variable, names.method);
        code.push_str(&format!(
            "\n        if not {accessor}IsNone():\n            self.{name} = []\n            for i in range({accessor}Length()):\n                if {accessor}(i) is None:\n                    self.{name}.append(None)\n                else:\n                    {instance} = {object_type}.InitFromObj({accessor}(i))\n                    self.{name}.append({instance})"
        ));
        Ok(())
    }

    fn unpack_scalar_vector(&self, field: &FieldDef, names: &Names, code: &mut String) {
        let name = &names.field;
        let accessor = format!("{}.{}", names.table_variable, names.method);
        let copy = |level: usize| {
            format!(
                "{0}self.{name} = []{0}for i in range({accessor}Length()):{1}self.{name}.append({accessor}(i))",
                indents(level),
                indents(level + 1)
            )
        };
        code.push_str(&format!("\n        if not {accessor}IsNone():"));
        if field.ty.element.is_scalar() && self.idl.opts.python_gen_numpy {
            code.push_str(&format!(
                "\n            if np is None:{}\n            else:\n                self.{name} = {accessor}AsNumpy()",
                copy(4)
            ));
        } else {
            code.push_str(&copy(3));
        }
    }

    // Packing.

    fn gen_pack_for_struct(&self, def: &StructDef, code: &mut String) -> Result<(), CodeGenError> {
        code.push_str(&format!(
            "\n    # {}\n    def Pack(self, builder):\n        return Create{}(builder",
            self.namer.object_type(def),
            self.namer.function(def)
        ));
        self.struct_builder_args(def, "self.", StructArgs::Members, code)?;
        code.push_str(")\n");
        Ok(())
    }

    fn gen_pack_for_table(&self, def: &StructDef, code: &mut String) -> Result<(), CodeGenError> {
        let table = self.namer.type_(def);
        let variable = self.namer.variable(def);
        // Everything outside of the table has to be written before it starts.
        let mut before = String::new();
        let mut inside = format!("\n        {table}Start(builder)");
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            let names = self.names(def, field);
            let name = &names.field;
            if field.is_scalar() {
                // The builder leaves out default values.
                inside.push_str(&format!("\n        {}", names.add(&format!("self.{name}"))));
                continue;
            }
            let present = format!("\n        if self.{name} is not None:");
            inside.push_str(&present);
            if self.idl.is_struct(&field.ty) {
                inside.push_str(&format!("\n            {name} = self.{name}.Pack(builder)"));
            } else {
                before.push_str(&present);
                match field.ty.base_type {
                    BaseType::Struct | BaseType::Union => before
                        .push_str(&format!("\n            {name} = self.{name}.Pack(builder)")),
                    BaseType::String => before.push_str(&format!(
                        "\n            {name} = builder.CreateString(self.{name})"
                    )),
                    BaseType::Vector if field.ty.element == BaseType::Struct => {
                        self.pack_struct_vector(field, &names, &mut before);
                    }
                    BaseType::Vector => self.pack_scalar_vector(field, &names, &mut before),
                    _ => return Err(unsupported(&field.def, "unsupported field type")),
                }
            }
            inside.push_str(&format!("\n            {}", names.add(name)));
        }
        code.push_str(&format!(
            "\n    # {}\n    def Pack(self, builder):{before}{inside}\n        {variable} = {table}End(builder)\n        return {variable}\n",
            self.namer.object_type(def)
        ));
        Ok(())
    }

    /// Start a vector, and loop over its elements from the last to the first.
    fn start_vector(names: &Names, level: usize) -> String {
        let Names {
            field,
            method,
            table,
            ..
        } = names;
        format!(
            "{0}{table}Start{method}Vector(builder, len(self.{field})){0}for i in reversed(range(len(self.{field}))):{1}",
            indents(level),
            indents(level + 1)
        )
    }

    fn pack_struct_vector(&self, field: &FieldDef, names: &Names, code: &mut String) {
        let name = &names.field;
        let start = Self::start_vector(names, 3);
        if self.idl.is_struct(&field.ty.vector_type()) {
            code.push_str(&format!("{start}self.{name}[i].Pack(builder)"));
        } else {
            code.push_str(&format!(
                "\n            {name}list = []\n            for i in range(len(self.{name})):\n                {name}list.append(self.{name}[i].Pack(builder)){start}builder.PrependUOffsetTRelative({name}list[i])"
            ));
        }
        code.push_str(&format!("\n            {name} = builder.EndVector()"));
    }

    fn pack_scalar_vector(&self, field: &FieldDef, names: &Names, code: &mut String) {
        let name = &names.field;
        let prepend = prepend_element(field.ty.element);
        if field.ty.element == BaseType::String {
            code.push_str(&format!(
                "\n            {name}list = []\n            for i in range(len(self.{name})):\n                {name}list.append(builder.CreateString(self.{name}[i])){}builder.Prepend{prepend}({name}list[i])\n            {name} = builder.EndVector()",
                Self::start_vector(names, 3)
            ));
            return;
        }
        let mut level = 3;
        if self.idl.opts.python_gen_numpy {
            code.push_str(&format!(
                "\n            if np is not None and type(self.{name}) is np.ndarray:\n                {name} = builder.CreateNumpyVector(self.{name})\n            else:"
            ));
            level = 4;
        }
        code.push_str(&format!(
            "{}builder.Prepend{prepend}(self.{name}[i]){}{name} = builder.EndVector()",
            Self::start_vector(names, level),
            indents(level)
        ));
    }
}
