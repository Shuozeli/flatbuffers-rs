//! PHP generator, a port of upstream's `idl_gen_php.cpp` (Apache-2.0).

use super::base::{
    file, gen_comment, namespace_dir, unsupported, wrap_in_namespace, GENERATED_WARNING,
    TRIPLE_SLASH as COMMENT,
};
use super::model::{BaseType, Definition, EnumDef, FieldDef, Idl, StructDef, Type};
use super::text::{convert_snake, Case};
use crate::codegen::{CodeGenError, GeneratedFile};

const INDENT: &str = "    ";

pub(super) fn generate(idl: &Idl<'_>) -> Result<Vec<GeneratedFile>, CodeGenError> {
    let mut generator = Generator {
        idl,
        code: String::new(),
    };
    let mut files = Vec::new();
    for def in idl.enums.iter().filter(|def| !def.def.generated) {
        generator.gen_enum(def);
        files.push(generator.save(&def.def, false));
    }
    for def in idl.structs.iter().filter(|def| !def.def.generated) {
        generator.gen_struct(def)?;
        files.push(generator.save(&def.def, true));
    }
    Ok(files)
}

struct Generator<'a> {
    idl: &'a Idl<'a>,
    /// The code of the current type.
    code: String,
}

/// The .NET type of `ty`. Upstream looks it up in a table that has `VECTOR64`
/// before `STRUCT`, and so gets the type of the former for the latter.
fn type_basic(ty: &Type) -> &'static str {
    match ty.base_type {
        BaseType::Struct => BaseType::Vector64.net_type(),
        base_type => base_type.net_type(),
    }
}

fn upper_camel(name: &str) -> String {
    convert_snake(name, Case::UpperCamel)
}

fn lower_camel(name: &str) -> String {
    convert_snake(name, Case::LowerCamel)
}

impl<'a> Generator<'a> {
    /// Add code in which a tab stands for one level of indentation.
    fn emit(&mut self, text: &str) {
        self.code.push_str(&text.replace('\t', INDENT));
    }

    /// The file of the type whose code was just made.
    fn save(&mut self, def: &Definition, needs_imports: bool) -> GeneratedFile {
        let mut code = format!("<?php\n// {GENERATED_WARNING}\n\n");
        if !def.namespace.is_empty() {
            code.push_str(&format!("namespace {};\n\n", def.namespace.join("\\")));
        }
        if needs_imports {
            for class in ["Struct", "Table", "ByteBuffer", "FlatBufferBuilder"] {
                code.push_str(&format!("use \\Google\\FlatBuffers\\{class};\n"));
            }
            code.push('\n');
        }
        code.push_str(&std::mem::take(&mut self.code));
        let directory = namespace_dir(self.idl, &def.namespace, false);
        file(format!("{directory}{}.php", def.name), code)
    }

    fn gen_enum(&mut self, def: &EnumDef) {
        let name = def.name();
        gen_comment(&def.def.doc_comment, &mut self.code, &COMMENT, "");
        self.emit(&format!("class {name}\n{{\n"));
        for val in &def.vals {
            gen_comment(&val.doc_comment, &mut self.code, &COMMENT, INDENT);
            self.emit(&format!(
                "\tconst {} = {};\n",
                val.name,
                def.value_text(val)
            ));
        }
        self.emit("\n\tprivate static $names = array(\n");
        for val in &def.vals {
            self.emit(&format!("\t\t{name}::{0}=>\"{0}\",\n", val.name));
        }
        self.emit(
            "\t);\n\n\
             \tpublic static function Name($e)\n\
             \t{\n\
             \t\tif (!isset(self::$names[$e])) {\n\
             \t\t\tthrow new \\Exception();\n\
             \t\t}\n\
             \t\treturn self::$names[$e];\n\
             \t}\n\
             }\n",
        );
    }

    fn gen_struct(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        let name = def.name();
        gen_comment(&def.def.doc_comment, &mut self.code, &COMMENT, "");
        let base = if def.fixed { "Struct" } else { "Table" };
        self.emit(&format!("class {name} extends {base}\n{{\n"));
        if !def.fixed {
            self.gen_root_functions(name);
        }
        self.emit(&format!(
            "\t/**\n\
             \t * @param int $_i offset\n\
             \t * @param ByteBuffer $_bb\n\
             \t * @return {name}\n\
             \t **/\n\
             \tpublic function init($_i, ByteBuffer $_bb)\n\
             \t{{\n\
             \t\t$this->bb_pos = $_i;\n\
             \t\t$this->bb = $_bb;\n\
             \t\treturn $this;\n\
             \t}}\n\n"
        ));
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            self.gen_accessor(def, field)?;
        }
        if def.fixed {
            self.gen_struct_builder(def)?;
        } else {
            self.gen_table_builders(def);
        }
        self.emit("}\n");
        Ok(())
    }

    fn gen_root_functions(&mut self, name: &str) {
        self.emit(&format!(
            "\t/**\n\
             \t * @param ByteBuffer $bb\n\
             \t * @return {name}\n\
             \t */\n\
             \tpublic static function getRootAs{name}(ByteBuffer $bb)\n\
             \t{{\n\
             \t\t$obj = new {name}();\n\
             \t\treturn ($obj->init($bb->getInt($bb->getPosition()) + $bb->getPosition(), $bb));\n\
             \t}}\n\n"
        ));
        let identifier = &self.idl.file_identifier;
        if !identifier.is_empty() {
            self.emit(&format!(
                "\tpublic static function {name}Identifier()\n\
                 \t{{\n\
                 \t\treturn \"{identifier}\";\n\
                 \t}}\n\n\
                 \tpublic static function {name}BufferHasIdentifier(ByteBuffer $buf)\n\
                 \t{{\n\
                 \t\treturn self::__has_identifier($buf, self::{name}Identifier());\n\
                 \t}}\n\n"
            ));
        }
        let extension = &self.idl.file_extension;
        if !extension.is_empty() {
            self.emit(&format!(
                "\tpublic static function {name}Extension()\n\
                 \t{{\n\
                 \t\treturn \"{extension}\";\n\
                 \t}}\n\n"
            ));
        }
    }

    // Accessors

    fn gen_accessor(&mut self, def: &StructDef, field: &FieldDef) -> Result<(), CodeGenError> {
        gen_comment(&field.def.doc_comment, &mut self.code, &COMMENT, INDENT);
        let ty = &field.ty;
        let offset = field.offset;
        let name = upper_camel(field.name());
        let type_name = self.type_get(ty);
        let lookup = format!("\t\t$o = $this->__offset({offset});\n");
        let default = self.default_value(field);
        let text = match ty.base_type {
            base_type if base_type.is_scalar() && def.fixed => format!(
                "\t/**\n\
                 \t * @return {type_name}\n\
                 \t */\n\
                 \tpublic function Get{name}()\n\
                 \t{{\n\
                 \t\treturn $this->bb->get{}($this->bb_pos + {offset});\n\
                 \t}}\n\n",
                upper_camel(&type_name)
            ),
            base_type if base_type.is_scalar() => format!(
                "\t/**\n\
                 \t * @return {type_name}\n\
                 \t */\n\
                 \tpublic function get{name}()\n\
                 \t{{\n\
                 {lookup}\
                 \t\treturn $o != 0 ? $this->bb->get{}($o + $this->bb_pos) : {default};\n\
                 \t}}\n\n",
                upper_camel(&type_name)
            ),
            BaseType::Struct if def.fixed => format!(
                "\t/**\n\
                 \t * @return {type_name}\n\
                 \t */\n\
                 \tpublic function get{name}()\n\
                 \t{{\n\
                 \t\t$obj = new {type_name}();\n\
                 \t\t$obj->init($this->bb_pos + {offset}, $this->bb);\n\
                 \t\treturn $obj;\n\
                 \t}}\n\n"
            ),
            BaseType::Struct => {
                let position = if self.idl.is_struct(ty) {
                    "$o + $this->bb_pos"
                } else {
                    "$this->__indirect($o + $this->bb_pos)"
                };
                format!(
                    "\tpublic function get{name}()\n\
                     \t{{\n\
                     \t\t$obj = new {}();\n\
                     {lookup}\
                     \t\treturn $o != 0 ? $obj->init({position}, $this->bb) : {default};\n\
                     \t}}\n\n",
                    upper_camel(&type_name)
                )
            }
            BaseType::String => format!(
                "\tpublic function get{name}()\n\
                 \t{{\n\
                 {lookup}\
                 \t\treturn $o != 0 ? $this->__string($o + $this->bb_pos) : {default};\n\
                 \t}}\n\n"
            ),
            BaseType::Union => format!(
                "\t/**\n\
                 \t * @return{}\n\
                 \t */\n\
                 \tpublic function get{name}($obj)\n\
                 \t{{\n\
                 {lookup}\
                 \t\treturn $o != 0 ? $this->__union($obj, $o) : null;\n\
                 \t}}\n\n",
                ty.base_type.net_type()
            ),
            BaseType::Vector => self.vector_accessors(field, &name, &type_name, &default),
            _ => return Err(unsupported(&field.def, "the field type is not supported")),
        };
        self.emit(&text);
        Ok(())
    }

    fn vector_accessors(
        &self,
        field: &FieldDef,
        name: &str,
        type_name: &str,
        default: &str,
    ) -> String {
        let element = field.ty.vector_type();
        let size = self.idl.inline_size(&element);
        let offset = field.offset;
        let lookup = format!("\t\t$o = $this->__offset({offset});\n");
        let start = format!("$this->__vector($o) + $j * {size}");
        let mut text = match element.base_type {
            BaseType::Union => format!(
                "\t/**\n\
                 \t * @param int offset\n\
                 \t * @return {type_name}\n\
                 \t */\n\
                 \tpublic function get{name}($j, $obj)\n\
                 \t{{\n\
                 {lookup}\
                 \t\treturn $o != 0 ? $this->__union($obj, {start} - $this->bb_pos) : null;\n\
                 \t}}\n\n"
            ),
            BaseType::Struct => {
                let position = if self.idl.is_struct(&element) {
                    format!("$this->__vector($o) + $j *{size}")
                } else {
                    format!("$this->__indirect({start})")
                };
                format!(
                    "\t/**\n\
                     \t * @return{}\n\
                     \t */\n\
                     \tpublic function get{name}($j)\n\
                     \t{{\n\
                     {lookup}\
                     \t\t$obj = new {}();\n\
                     \t\treturn $o != 0 ? $obj->init({position}, $this->bb) : null;\n\
                     \t}}\n\n",
                    type_basic(&field.ty),
                    upper_camel(type_name)
                )
            }
            _ => {
                let read = if element.is_string() {
                    "$this->__string".to_string()
                } else {
                    format!("$this->bb->get{}", upper_camel(type_name))
                };
                format!(
                    "\t/**\n\
                     \t * @param int offset\n\
                     \t * @return {type_name}\n\
                     \t */\n\
                     \tpublic function get{name}($j)\n\
                     \t{{\n\
                     {lookup}\
                     \t\treturn $o != 0 ? {read}({start}) : {default};\n\
                     \t}}\n\n"
                )
            }
        };
        text.push_str(&format!(
            "\t/**\n\
             \t * @return int\n\
             \t */\n\
             \tpublic function get{name}Length()\n\
             \t{{\n\
             {lookup}\
             \t\treturn $o != 0 ? $this->__vector_len($o) : 0;\n\
             \t}}\n\n"
        ));
        if element.base_type == BaseType::UChar {
            text.push_str(&format!(
                "\t/**\n\
                 \t * @return string\n\
                 \t */\n\
                 \tpublic function get{name}Bytes()\n\
                 \t{{\n\
                 \t\treturn $this->__vector_as_bytes({offset});\n\
                 \t}}\n\n"
            ));
        }
        text
    }

    // Builders

    fn gen_struct_builder(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        let mut args = String::new();
        self.struct_builder_args(def, "", &mut args)?;
        let mut body = String::new();
        self.struct_builder_body(def, "", &mut body)?;
        self.emit(&format!(
            "\n\
             \t/**\n\
             \t * @return int offset\n\
             \t */\n\
             \tpublic static function create{}(FlatBufferBuilder $builder{args})\n\
             \t{{\n\
             {body}\
             \t\treturn $builder->offset();\n\
             \t}}\n",
            def.name()
        ));
        Ok(())
    }

    fn target(&self, field: &FieldDef) -> Result<&'a StructDef, CodeGenError> {
        let idl: &'a Idl<'a> = self.idl;
        idl.type_struct(&field.ty)
            .ok_or_else(|| unsupported(&field.def, "the type of the field is not known"))
    }

    /// Arguments of a constructor. Those of a nested struct are prefixed with
    /// the name of its field.
    fn struct_builder_args(
        &self,
        def: &StructDef,
        prefix: &str,
        out: &mut String,
    ) -> Result<(), CodeGenError> {
        for field in &def.fields {
            if self.idl.is_struct(&field.ty) {
                let prefix = format!("{prefix}{}_", field.name());
                self.struct_builder_args(self.target(field)?, &prefix, out)?;
            } else {
                out.push_str(&format!(", ${prefix}{}", lower_camel(field.name())));
            }
        }
        Ok(())
    }

    fn struct_builder_body(
        &self,
        def: &StructDef,
        prefix: &str,
        out: &mut String,
    ) -> Result<(), CodeGenError> {
        out.push_str(&format!(
            "\t\t$builder->prep({}, {});\n",
            def.minalign, def.bytesize
        ));
        for field in def.fields.iter().rev() {
            if field.padding != 0 {
                out.push_str(&format!("\t\t$builder->pad({});\n", field.padding));
            }
            if self.idl.is_struct(&field.ty) {
                let prefix = format!("{prefix}{}_", field.name());
                self.struct_builder_body(self.target(field)?, &prefix, out)?;
            } else {
                out.push_str(&format!(
                    "\t\t$builder->put{}(${prefix}{});\n",
                    self.method(&field.ty),
                    lower_camel(field.name())
                ));
            }
        }
        Ok(())
    }

    fn gen_table_builders(&mut self, def: &StructDef) {
        self.gen_start_and_create(def);
        for (slot, field) in def.fields.iter().enumerate() {
            if field.deprecated {
                continue;
            }
            self.gen_add_field(field, slot);
            if field.ty.is_vector() {
                self.gen_vector_builders(field);
            }
        }
        self.gen_end(def);
    }

    fn gen_start_and_create(&mut self, def: &StructDef) {
        let name = def.name();
        let count = def.fields.len();
        let mut args = String::new();
        let mut adds = String::new();
        for (slot, field) in def.fields.iter().enumerate() {
            if field.deprecated {
                continue;
            }
            // Also after a deprecated first field, as upstream does.
            if slot != 0 {
                args.push_str(", ");
            }
            args.push_str(&format!("${}", field.name()));
            adds.push_str(&format!(
                "\t\tself::add{}($builder, ${});\n",
                upper_camel(field.name()),
                field.name()
            ));
        }
        self.emit(&format!(
            "\t/**\n\
             \t * @param FlatBufferBuilder $builder\n\
             \t * @return void\n\
             \t */\n\
             \tpublic static function start{name}(FlatBufferBuilder $builder)\n\
             \t{{\n\
             \t\t$builder->StartObject({count});\n\
             \t}}\n\n\
             \t/**\n\
             \t * @param FlatBufferBuilder $builder\n\
             \t * @return {name}\n\
             \t */\n\
             \tpublic static function create{name}(FlatBufferBuilder $builder, {args})\n\
             \t{{\n\
             \t\t$builder->startObject({count});\n\
             {adds}\
             \t\t$o = $builder->endObject();\n\
             {}\
             \t\treturn $o;\n\
             \t}}\n\n",
            required_checks(def)
        ));
    }

    fn gen_add_field(&mut self, field: &FieldDef, slot: usize) {
        let name = upper_camel(field.name());
        if field.ty.base_type == BaseType::Union {
            self.emit(&format!(
                "\tpublic static function add{name}(FlatBufferBuilder $builder, $offset)\n\
                 \t{{\n\
                 \t\t$builder->addOffsetX({slot}, $offset, 0);\n\
                 \t}}\n\n"
            ));
            return;
        }
        let variable = lower_camel(field.name());
        // Upstream ignores the default of a bool.
        let default = if field.ty.base_type.is_bool() {
            "false"
        } else {
            &field.constant
        };
        self.emit(&format!(
            "\t/**\n\
             \t * @param FlatBufferBuilder $builder\n\
             \t * @param {}\n\
             \t * @return void\n\
             \t */\n\
             \tpublic static function add{name}(FlatBufferBuilder $builder, ${variable})\n\
             \t{{\n\
             \t\t$builder->add{}X({slot}, ${variable}, {default});\n\
             \t}}\n\n",
            type_basic(&field.ty),
            self.method(&field.ty)
        ));
    }

    fn gen_vector_builders(&mut self, field: &FieldDef) {
        let name = upper_camel(field.name());
        let element = field.ty.vector_type();
        let size = self.idl.inline_size(&element);
        let alignment = self.idl.inline_alignment(&element);
        let method = if element.base_type.is_scalar() {
            upper_camel(element.base_type.net_type())
        } else {
            "Offset".to_string()
        };
        self.emit(&format!(
            "\t/**\n\
             \t * @param FlatBufferBuilder $builder\n\
             \t * @param array offset array\n\
             \t * @return int vector offset\n\
             \t */\n\
             \tpublic static function create{name}Vector(FlatBufferBuilder $builder, array $data)\n\
             \t{{\n\
             \t\t$builder->startVector({size}, count($data), {alignment});\n\
             \t\tfor ($i = count($data) - 1; $i >= 0; $i--) {{\n\
             \t\t\t$builder->put{method}($data[$i]);\n\
             \t\t}}\n\
             \t\treturn $builder->endVector();\n\
             \t}}\n\n\
             \t/**\n\
             \t * @param FlatBufferBuilder $builder\n\
             \t * @param int $numElems\n\
             \t * @return void\n\
             \t */\n\
             \tpublic static function start{name}Vector(FlatBufferBuilder $builder, $numElems)\n\
             \t{{\n\
             \t\t$builder->startVector({size}, $numElems, {alignment});\n\
             \t}}\n\n"
        ));
    }

    fn gen_end(&mut self, def: &StructDef) {
        let name = def.name();
        self.emit(&format!(
            "\t/**\n\
             \t * @param FlatBufferBuilder $builder\n\
             \t * @return int table offset\n\
             \t */\n\
             \tpublic static function end{name}(FlatBufferBuilder $builder)\n\
             \t{{\n\
             \t\t$o = $builder->endObject();\n\
             {}\
             \t\treturn $o;\n\
             \t}}\n",
            required_checks(def)
        ));
        if self.idl.root().is_some_and(|root| std::ptr::eq(root, def)) {
            let identifier = match self.idl.file_identifier.as_str() {
                "" => String::new(),
                identifier => format!(", \"{identifier}\""),
            };
            self.emit(&format!(
                "\n\
                 \tpublic static function finish{name}Buffer(FlatBufferBuilder $builder, $offset)\n\
                 \t{{\n\
                 \t\t$builder->finish($offset{identifier});\n\
                 \t}}\n"
            ));
        }
    }

    // Types and values

    /// The method name for use with add/put calls.
    fn method(&self, ty: &Type) -> String {
        if ty.base_type.is_scalar() {
            upper_camel(ty.base_type.net_type())
        } else if self.idl.is_struct(ty) {
            "Struct".to_string()
        } else {
            "Offset".to_string()
        }
    }

    /// The type of a value; for a vector that of its elements.
    fn type_get(&self, ty: &Type) -> String {
        match (ty.base_type, self.idl.type_struct(ty)) {
            (base_type, _) if base_type.is_scalar() => base_type.net_type().to_string(),
            (BaseType::String, _) => "string".to_string(),
            (BaseType::Vector, _) => self.type_get(&ty.vector_type()),
            (BaseType::Struct, Some(def)) => def.name().to_string(),
            _ => "Table".to_string(),
        }
    }

    fn default_value(&self, field: &FieldDef) -> String {
        let constant = field.constant.as_str();
        if let Some(def) = self.idl.type_enum(&field.ty) {
            if let Some(val) = def.find_by_value(constant) {
                let name = wrap_in_namespace("\\", "\\", &def.def.namespace, def.name());
                return format!("{name}::{}", val.name);
            }
        }
        match field.ty.base_type {
            BaseType::Bool => (constant != "0").to_string(),
            BaseType::String => "null".to_string(),
            // Upstream reads both as signed: 0 if the value does not fit.
            BaseType::Long | BaseType::ULong => constant.parse::<i64>().unwrap_or(0).to_string(),
            _ => constant.to_string(),
        }
    }
}

/// The checks for required fields at the end of a table.
fn required_checks(def: &StructDef) -> String {
    def.fields
        .iter()
        .filter(|field| !field.deprecated && field.is_required())
        .map(|field| {
            format!(
                "\t\t$builder->required($o, {});  // {}\n",
                field.offset,
                field.name()
            )
        })
        .collect()
}
