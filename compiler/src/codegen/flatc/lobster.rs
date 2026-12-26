//! Lobster generator, a port of upstream's `idl_gen_lobster.cpp`.

use super::base::{
    file, gen_comment, generated_file_name, unsupported, wrap_in_namespace, CommentConfig,
    GENERATED_WARNING,
};
use super::model::{BaseType, Definition, EnumDef, FieldDef, Idl, StructDef, Type};
use super::text::{convert_snake, Case};
use crate::codegen::{CodeGenError, GeneratedFile};

const KEYWORDS: &[&str] = &[
    "nil",
    "true",
    "false",
    "return",
    "struct",
    "class",
    "import",
    "int",
    "float",
    "string",
    "any",
    "def",
    "is",
    "from",
    "program",
    "private",
    "coroutine",
    "resource",
    "enum",
    "typeof",
    "var",
    "let",
    "pakfile",
    "switch",
    "case",
    "default",
    "namespace",
    "not",
    "and",
    "or",
    "bool",
];

/// Upstream passes no comment configuration, which means `///`.
const COMMENT: CommentConfig = super::base::TRIPLE_SLASH;

pub(super) fn generate(idl: &Idl<'_>) -> Result<Vec<GeneratedFile>, CodeGenError> {
    let mut generator = Generator {
        idl,
        code: format!("// {GENERATED_WARNING}\nimport flatbuffers\n\n"),
        current_namespace: String::new(),
    };
    for def in &idl.enums {
        generator.gen_enum(def);
    }
    for def in &idl.structs {
        generator.gen_struct_pre_decl(def);
    }
    for def in &idl.structs {
        generator.gen_struct(def)?;
    }
    Ok(vec![file(
        generated_file_name(idl, "lobster"),
        generator.code,
    )])
}

struct Generator<'a> {
    idl: &'a Idl<'a>,
    code: String,
    current_namespace: String,
}

fn escape(name: &str) -> String {
    if KEYWORDS.contains(&name) {
        format!("{name}_")
    } else {
        name.to_string()
    }
}

fn namespaced_name(def: &Definition) -> String {
    wrap_in_namespace("", ".", &def.namespace, &escape(&def.name))
}

fn type_name(base_type: BaseType) -> String {
    let bits = base_type.size_of() * 8;
    if base_type.is_integer() {
        let prefix = if base_type.is_unsigned() {
            "uint"
        } else {
            "int"
        };
        format!("{prefix}{bits}")
    } else if base_type.is_float() {
        format!("float{bits}")
    } else {
        match base_type {
            BaseType::String => "string",
            BaseType::Struct => "table",
            _ => "none",
        }
        .to_string()
    }
}

impl Generator<'_> {
    fn lobster_type(&self, ty: &Type) -> String {
        if ty.base_type.is_float() {
            return "float".to_string();
        }
        if ty.base_type.is_bool() {
            return "bool".to_string();
        }
        match self.idl.type_enum(ty) {
            Some(def) if ty.base_type.is_scalar() => escape(def.name()),
            _ if ty.base_type.is_scalar() => "int".to_string(),
            _ => "flatbuffers.offset".to_string(),
        }
    }

    /// The method name for use with add/put calls.
    fn method(&self, ty: &Type) -> String {
        if ty.base_type.is_scalar() {
            convert_snake(ty.base_type.python_type(), Case::UpperCamel)
        } else if self.idl.is_struct(ty) {
            "Struct".to_string()
        } else {
            "UOffsetTRelative".to_string()
        }
    }

    /// The table or struct behind a field that must have one.
    fn target<'b>(&'b self, field: &FieldDef, ty: &Type) -> Result<&'b StructDef, CodeGenError> {
        self.idl
            .type_struct(ty)
            .ok_or_else(|| unsupported(&field.def, "union members must be tables or structs"))
    }

    fn gen_struct_accessor(
        &mut self,
        def: &StructDef,
        field: &FieldDef,
    ) -> Result<(), CodeGenError> {
        gen_comment(&field.def.doc_comment, &mut self.code, &COMMENT, "    ");
        let ty = &field.ty;
        let offset = field.offset;
        let head = format!("    def {}", escape(field.name()));
        let text = match ty.base_type {
            base_type if base_type.is_scalar() => self.scalar_accessor(def, field, &head),
            BaseType::Struct => {
                let target = self.target(field, ty)?;
                let name = namespaced_name(&target.def);
                if def.fixed {
                    format!(
                        "{head}() -> {name}:\n        return {name}{{ buf_, pos_ + {offset} }}\n"
                    )
                } else {
                    let kind = if target.fixed { "struct" } else { "table" };
                    let (mark, result) = if field.is_required() {
                        ("", format!("{name} {{ buf_, assert o }}"))
                    } else {
                        ("?", format!("if o: {name} {{ buf_, o }} else: nil"))
                    };
                    format!(
                        "{head}() -> {name}{mark}:\n        let o = flatbuffers.field_{kind}(buf_, pos_, {offset})\n        return {result}\n"
                    )
                }
            }
            BaseType::String => format!(
                "{head}() -> string:\n        return flatbuffers.field_string(buf_, pos_, {offset})\n"
            ),
            BaseType::Vector => {
                let element = ty.vector_type();
                let size = self.idl.inline_size(&element);
                if element.base_type == BaseType::Struct {
                    let target = self.target(field, &element)?;
                    let name = namespaced_name(&target.def);
                    let mut start =
                        format!("flatbuffers.field_vector(buf_, pos_, {offset}) + i * {size}");
                    if !target.fixed {
                        start = format!("flatbuffers.indirect(buf_, {start})");
                    }
                    format!("{head}(i:int) -> {name}:\n        return {name} {{ buf_, {start} }}\n")
                } else {
                    let (result, read) = if element.is_string() {
                        ("string".to_string(), "flatbuffers.string".to_string())
                    } else {
                        (
                            self.lobster_type(&element),
                            format!("read_{}_le", type_name(element.base_type)),
                        )
                    };
                    format!(
                        "{head}(i:int) -> {result}:\n        return {read}(buf_, buf_.flatbuffers.field_vector(pos_, {offset}) + i * {size})\n"
                    )
                }
            }
            BaseType::Union => {
                let mut text = String::new();
                for val in self.idl.type_enum(ty).into_iter().flat_map(|def| &def.vals) {
                    if val.is_non_zero() {
                        let target = self.target(field, &val.union_type)?;
                        text.push_str(&format!(
                            "{head}_as_{}():\n        return {} {{ buf_, flatbuffers.field_table(buf_, pos_, {offset}) }}\n",
                            val.name,
                            namespaced_name(&target.def)
                        ));
                    }
                }
                text
            }
            _ => return Err(unsupported(&field.def, "unsupported field type")),
        };
        self.code.push_str(&text);
        if ty.is_vector() {
            self.code.push_str(&format!(
                "{head}_length() -> int:\n        return flatbuffers.field_vector_len(buf_, pos_, {offset})\n"
            ));
        }
        Ok(())
    }

    fn scalar_accessor(&self, def: &StructDef, field: &FieldDef, head: &str) -> String {
        let ty = &field.ty;
        let offset = field.offset;
        let name = type_name(ty.base_type);
        let mut access = if def.fixed {
            format!("buf_.read_{name}_le(pos_ + {offset})")
        } else {
            let default = if !field.is_optional() {
                field.constant.as_str()
            } else if ty.base_type.is_float() {
                "0.0"
            } else {
                "0"
            };
            let access = format!("flatbuffers.field_{name}(buf_, pos_, {offset}, {default})");
            if ty.base_type.is_bool() {
                format!("bool({access})")
            } else {
                access
            }
        };
        if let Some(enum_def) = self.idl.type_enum(ty) {
            access = format!("{}({access})", escape(enum_def.name()));
        }
        let result = self.lobster_type(ty);
        if field.is_optional() {
            format!(
                "{head}() -> {result}, bool:\n        return {access}, flatbuffers.field_present(buf_, pos_, {offset})\n"
            )
        } else {
            format!("{head}() -> {result}:\n        return {access}\n")
        }
    }

    fn gen_table_builders(&mut self, def: &StructDef) {
        let name = escape(def.name());
        let mut code = format!(
            "struct {name}Builder:\n    b_:flatbuffers.builder\n    def start():\n        b_.StartObject({})\n        return this\n",
            def.fields.len()
        );
        for (slot, field) in def.fields.iter().enumerate() {
            if field.deprecated {
                continue;
            }
            let field_name = escape(field.name());
            code.push_str(&format!(
                "    def add_{field_name}({field_name}:{}):\n        b_.Prepend{}Slot({slot}, {field_name}",
                self.lobster_type(&field.ty),
                self.method(&field.ty)
            ));
            if field.is_scalar() && !field.is_optional() {
                code.push_str(&format!(", {}", field.constant));
            }
            code.push_str(")\n        return this\n");
        }
        code.push_str("    def end():\n        return b_.EndObject()\n\n");
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            if !field.ty.is_vector() {
                continue;
            }
            let camel = convert_snake(&escape(field.name()), Case::UpperCamel);
            let element = field.ty.vector_type();
            let alignment = self.idl.inline_alignment(&element);
            let size = self.idl.inline_size(&element);
            code.push_str(&format!(
                "def {name}Start{camel}Vector(b_:flatbuffers.builder, n_:int):\n    b_.StartVector({size}, n_, {alignment})\n"
            ));
            if !self.idl.is_struct(&element) {
                code.push_str(&format!(
                    "def {name}Create{camel}Vector(b_:flatbuffers.builder, v_:[{}]):\n    b_.StartVector({size}, v_.length, {alignment})\n    reverse(v_) e_: b_.Prepend{}(e_)\n    return b_.EndVector(v_.length)\n",
                    self.lobster_type(&element),
                    self.method(&element)
                ));
            }
            code.push('\n');
        }
        self.code.push_str(&code);
    }

    fn gen_struct_pre_decl(&mut self, def: &StructDef) {
        if def.def.generated {
            return;
        }
        self.check_namespace(&def.def);
        self.code
            .push_str(&format!("class {}\n\n", escape(def.name())));
    }

    fn gen_struct(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        if def.def.generated {
            return Ok(());
        }
        self.check_namespace(&def.def);
        gen_comment(&def.def.doc_comment, &mut self.code, &COMMENT, "");
        let name = escape(def.name());
        self.code
            .push_str(&format!("class {name} : flatbuffers.handle\n"));
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            self.gen_struct_accessor(def, field)?;
        }
        self.code.push('\n');
        if def.fixed {
            self.gen_struct_builder(def);
        } else {
            self.code.push_str(&format!(
                "def GetRootAs{name}(buf:string): return {name} {{ buf, flatbuffers.indirect(buf, 0) }}\n\n"
            ));
            self.gen_table_builders(def);
        }
        Ok(())
    }

    fn gen_enum(&mut self, def: &EnumDef) {
        if def.def.generated {
            return;
        }
        self.check_namespace(&def.def);
        gen_comment(&def.def.doc_comment, &mut self.code, &COMMENT, "");
        self.code
            .push_str(&format!("enum {}:\n", escape(def.name())));
        for val in &def.vals {
            gen_comment(&val.doc_comment, &mut self.code, &COMMENT, "    ");
            self.code.push_str(&format!(
                "    {}_{} = {}\n",
                def.name(),
                escape(&val.name),
                def.value_text(val)
            ));
        }
        self.code.push('\n');
    }

    /// Arguments of a constructor. Those of a nested struct are prefixed with
    /// the name of its field.
    fn struct_builder_args(&self, def: &StructDef, prefix: &str, out: &mut String) {
        for field in &def.fields {
            let name = format!("{prefix}{}", escape(field.name()));
            match self.idl.type_struct(&field.ty) {
                Some(nested) => self.struct_builder_args(nested, &format!("{name}_"), out),
                None => out.push_str(&format!(", {name}:{}", self.lobster_type(&field.ty))),
            }
        }
    }

    fn struct_builder_body(&self, def: &StructDef, prefix: &str, out: &mut String) {
        out.push_str(&format!(
            "    b_.Prep({}, {})\n",
            def.minalign, def.bytesize
        ));
        for field in def.fields.iter().rev() {
            if field.padding != 0 {
                out.push_str(&format!("    b_.Pad({})\n", field.padding));
            }
            let name = format!("{prefix}{}", escape(field.name()));
            match self.idl.type_struct(&field.ty) {
                Some(nested) => self.struct_builder_body(nested, &format!("{name}_"), out),
                None => out.push_str(&format!(
                    "    b_.Prepend{}({name})\n",
                    self.method(&field.ty)
                )),
            }
        }
    }

    fn gen_struct_builder(&mut self, def: &StructDef) {
        let mut code = format!("def Create{}(b_:flatbuffers.builder", escape(def.name()));
        self.struct_builder_args(def, "", &mut code);
        code.push_str("):\n");
        self.struct_builder_body(def, "", &mut code);
        code.push_str("    return b_.Offset()\n\n");
        self.code.push_str(&code);
    }

    fn check_namespace(&mut self, def: &Definition) {
        let namespace = def.namespace.join(".");
        if namespace == self.current_namespace {
            return;
        }
        self.code.push_str(&format!("namespace {namespace}\n\n"));
        self.current_namespace = namespace;
    }
}
