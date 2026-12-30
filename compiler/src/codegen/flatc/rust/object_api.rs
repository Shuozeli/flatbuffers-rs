//! The object API of tables.

use super::super::model::{FieldDef, StructDef};
use super::types::{DefaultContext, FullType};
use super::Generator;
use crate::codegen::CodeGenError;

impl<'a> Generator<'a> {
    /// Run `gen` for every field that is not deprecated, indented by one level.
    fn for_object_fields(
        &mut self,
        def: &'a StructDef,
        mut gen: impl FnMut(&mut Self, &'a FieldDef, FullType<'a>) -> Result<(), CodeGenError>,
    ) -> Result<(), CodeGenError> {
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            let object_type = self.object_field_type(field, true)?;
            self.code.set("FIELD_OTY", object_type);
            self.code.set("FIELD", self.namer.field(field));
            let full_type = self.full_type(&field.ty)?;
            self.code.increment_indent();
            gen(self, field, full_type)?;
            self.code.decrement_indent();
        }
        Ok(())
    }

    pub(super) fn gen_table_unpack(&mut self, def: &'a StructDef) -> Result<(), CodeGenError> {
        self.code.set("STRUCT_OTY", self.namer.object_type(def));
        self.code
            .add("    pub fn unpack(&self) -> {{STRUCT_OTY}} {");
        self.for_object_fields(def, Self::gen_unpacked_field)?;
        self.code.add("        {{STRUCT_OTY}} {");
        self.for_object_fields(def, |this, _, full_type| {
            if !matches!(full_type, FullType::UnionKey(_)) {
                this.code.add("        {{FIELD}},");
            }
            Ok(())
        })?;
        self.code.add("        }");
        self.code.add("    }");
        Ok(())
    }

    fn gen_unpacked_field(
        &mut self,
        field: &'a FieldDef,
        full_type: FullType<'a>,
    ) -> Result<(), CodeGenError> {
        let expression = match full_type {
            FullType::Scalar | FullType::EnumKey(_) => {
                self.code.add("    let {{FIELD}} = self.{{FIELD}}();");
                return Ok(());
            }
            FullType::UnionKey(_) => return Ok(()),
            FullType::UnionValue(union) => {
                self.code.set("ENUM_TY", self.wrap_def(&union.def));
                self.code
                    .set("NATIVE_ENUM_NAME", self.native_name(&union.def));
                let method = self.namer.legacy_rust_union_type_method(field);
                self.code.set("UNION_TYPE_METHOD", method);
                self.code
                    .add("    let {{FIELD}} = match self.{{UNION_TYPE_METHOD}}() {");
                self.code
                    .add("        {{ENUM_TY}}::NONE => {{NATIVE_ENUM_NAME}}::NONE,");
                for variant in self.union_variants(union)? {
                    self.set_object_variant(variant);
                    self.code.add_lines(
                        r#"
        {{ENUM_TY}}::{{VARIANT_NAME}} => {{NATIVE_ENUM_NAME}}::{{NATIVE_VARIANT}}(alloc::boxed::Box::new(
            self.{{FIELD}}_as_{{U_ELEMENT_NAME}}()
                .expect("Invalid union table, expected `{{ENUM_TY}}::{{VARIANT_NAME}}`.")
                .unpack()
        )),
"#,
                    );
                }
                self.code.add("        _ => {{NATIVE_ENUM_NAME}}::NONE,");
                self.code.add("    };");
                return Ok(());
            }
            FullType::String => "alloc::string::ToString::to_string(x)",
            FullType::Struct(_) => "x.unpack()",
            FullType::Table(_) => "alloc::boxed::Box::new(x.unpack())",
            FullType::VectorOfScalar | FullType::VectorOfEnumKey(_) => "x.into_iter().collect()",
            FullType::VectorOfString => {
                "x.iter().map(|s| alloc::string::ToString::to_string(s)).collect()"
            }
            FullType::VectorOfStruct(_)
            | FullType::VectorOfTable(_)
            | FullType::ArrayOfScalar
            | FullType::ArrayOfStruct(_)
            | FullType::ArrayOfEnum(_) => "x.iter().map(|t| t.unpack()).collect()",
        };
        self.code.set("EXPR", expression);
        self.code.add_lines(if field.is_optional() {
            r#"
    let {{FIELD}} = self.{{FIELD}}().map(|x| {
        {{EXPR}}
    });
"#
        } else {
            r#"
    let {{FIELD}} = {
        let x = self.{{FIELD}}();
        {{EXPR}}
    };
"#
        });
        Ok(())
    }

    /// A struct that owns its values.
    pub(super) fn gen_table_object(&mut self, def: &'a StructDef) -> Result<(), CodeGenError> {
        self.code.set("STRUCT_OTY", self.namer.object_type(def));
        self.code.set("STRUCT_TY", self.namer.type_(def));
        self.code.add_lines(
            r#"

#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
{{ACCESS_TYPE}} struct {{STRUCT_OTY}} {
"#,
        );
        self.for_object_fields(def, |this, _, full_type| {
            // The key of a union is part of the union.
            if !matches!(full_type, FullType::UnionKey(_)) {
                this.code.add("pub {{FIELD}}: {{FIELD_OTY}},");
            }
            Ok(())
        })?;
        self.code.add_lines(
            r#"
}

impl Default for {{STRUCT_OTY}} {
    fn default() -> Self {
        Self {
"#,
        );
        self.for_object_fields(def, |this, field, full_type| {
            if !matches!(full_type, FullType::UnionKey(_)) {
                let default = this.default_value(field, DefaultContext::Object)?;
                this.code.set("DEFAULT", default);
                this.code.add("        {{FIELD}}: {{DEFAULT}},");
            }
            Ok(())
        })?;
        self.code.add_lines(
            r#"
        }
    }
}

impl {{STRUCT_OTY}} {
    pub fn pack<'b, A: ::flatbuffers::Allocator + 'b>(
        &self,
        _fbb: &mut ::flatbuffers::FlatBufferBuilder<'b, A>
    ) -> ::flatbuffers::WIPOffset<{{STRUCT_TY}}<'b>> {
"#,
        );
        self.for_object_fields(def, Self::gen_packed_field)?;
        self.code
            .add("        {{STRUCT_TY}}::create(_fbb, &{{STRUCT_TY}}Args{");
        self.for_object_fields(def, |this, _, _| {
            this.code.add("        {{FIELD}},");
            Ok(())
        })?;
        self.code.add_lines(
            r#"
        })
    }
}
"#,
        );
        Ok(())
    }

    /// A variable with the value for the arguments of `create`.
    fn gen_packed_field(
        &mut self,
        field: &'a FieldDef,
        full_type: FullType<'a>,
    ) -> Result<(), CodeGenError> {
        let expression = match full_type {
            FullType::Scalar | FullType::EnumKey(_) => {
                self.code.add("    let {{FIELD}} = self.{{FIELD}};");
                return Ok(());
            }
            FullType::UnionKey(_) => return Ok(()),
            FullType::UnionValue(union) => {
                self.code.set("ENUM_METHOD", self.namer.method(union));
                let method = self.namer.legacy_rust_union_type_method(field);
                self.code.set("DISCRIMINANT", method);
                self.code
                    .add("    let {{DISCRIMINANT}} = self.{{FIELD}}.{{ENUM_METHOD}}_type();");
                self.code
                    .add("    let {{FIELD}} = self.{{FIELD}}.pack(_fbb);");
                return Ok(());
            }
            FullType::Struct(_) => {
                // The struct needs a variable to be referenced.
                self.code.add(if field.is_required() {
                    "    let {{FIELD}}_tmp = Some(self.{{FIELD}}.pack());"
                } else {
                    "    let {{FIELD}}_tmp = self.{{FIELD}}.as_ref().map(|x| x.pack());"
                });
                self.code.add("    let {{FIELD}} = {{FIELD}}_tmp.as_ref();");
                return Ok(());
            }
            FullType::String => "_fbb.create_string(x)",
            FullType::Table(_) => "x.pack(_fbb)",
            FullType::VectorOfScalar | FullType::VectorOfEnumKey(_) => "_fbb.create_vector(x)",
            FullType::VectorOfStruct(_) => {
                "let w: alloc::vec::Vec<_> = x.iter().map(|t| t.pack()).collect();\
                 _fbb.create_vector(&w)"
            }
            FullType::VectorOfString => {
                "let w: alloc::vec::Vec<_> = x.iter().map(|s| _fbb.create_string(s)).collect();\
                 _fbb.create_vector(&w)"
            }
            FullType::VectorOfTable(_)
            | FullType::ArrayOfScalar
            | FullType::ArrayOfStruct(_)
            | FullType::ArrayOfEnum(_) => {
                "let w: alloc::vec::Vec<_> = x.iter().map(|t| t.pack(_fbb)).collect();\
                 _fbb.create_vector(&w)"
            }
        };
        self.code.set("EXPR", expression);
        self.code.add_lines(if field.is_optional() {
            r#"
    let {{FIELD}} = self.{{FIELD}}.as_ref().map(|x|{
        {{EXPR}}
    });
"#
        } else {
            r#"
    let {{FIELD}} = Some({
        let x = &self.{{FIELD}};
        {{EXPR}}
    });
"#
        });
        Ok(())
    }
}
