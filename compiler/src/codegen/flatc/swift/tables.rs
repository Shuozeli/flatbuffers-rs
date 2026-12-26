//! Tables, and what they share with the types that access structs in place.

use super::super::model::{BaseType, FieldDef, StructDef, Type};
use super::{string_literal, Generator, MUTABLE, VALIDATE_FUNC};
use crate::codegen::CodeGenError;

impl Generator<'_> {
    pub(super) fn gen_table(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        self.set_access_type(def.def.attributes.has("private"));
        self.gen_object_header(def);
        self.gen_table_accessors(def);
        self.gen_table_reader(def)?;
        self.gen_table_writer(def)?;
        if self.opts.generate_object_based_api {
            self.gen_object_table_extension(def)?;
        }
        self.code.add("");
        self.gen_verifier(def)?;
        self.outdent();
        self.code.add("}\n");
        if self.opts.gen_json_coders {
            self.gen_json_encoding(def)?;
        }
        Ok(())
    }

    /// Declaration, buffer access and initializers. Leaves the block open.
    pub(super) fn gen_object_header(&mut self, def: &StructDef) {
        self.gen_comment(&def.def.doc_comment);
        self.code.set("SHORT_STRUCTNAME", self.namer.type_(def));
        let name = self.namer.namespaced_type(&def.def);
        self.code.set("STRUCTNAME", name);
        let (kind, protocol, mutable) = if def.fixed {
            ("Struct", "FlatBufferStruct", MUTABLE)
        } else {
            ("Table", "FlatBufferVerifiableTable", "")
        };
        self.code.set("OBJECTTYPE", kind);
        self.code.set("PROTOCOL", protocol);
        self.code.set("MUTABLE", mutable);
        self.gen_os_version_checks();
        self.code.add(
            "{{ACCESS_TYPE}} struct {{STRUCTNAME}}{{MUTABLE}}: {{PROTOCOL}}, \
             FlatbuffersVectorInitializable\\",
        );
        if !def.fixed && self.opts.generate_object_based_api {
            self.code.add(", ObjectAPIPacker\\");
        }
        self.code.add(" {\n");
        self.indent();
        self.code.add(VALIDATE_FUNC);
        self.code
            .add("{{ACCESS_TYPE}} var __buffer: ByteBuffer! { return {{ACCESS}}.bb }");
        self.code.add("private var {{ACCESS}}: {{OBJECTTYPE}}\n");
        if !def.fixed {
            if !self.idl.file_identifier.is_empty() {
                let identifier = string_literal(&self.idl.file_identifier);
                self.code.add(format!(
                    "{{{{ACCESS_TYPE}}}} static var id: String {{ {identifier} }} "
                ));
                self.code.add(
                    "{{ACCESS_TYPE}} static func finish(_ fbb: inout FlatBufferBuilder, end: \
                     Offset, prefix: Bool = false) { fbb.finish(offset: end, fileId: \
                     {{STRUCTNAME}}.id, addPrefix: prefix) }",
                );
            }
            self.code.add("private init(_ t: Table) { {{ACCESS}} = t }");
        }
        self.code.add(
            "{{ACCESS_TYPE}} init(_ bb: ByteBuffer, o: Int32) { {{ACCESS}} = {{OBJECTTYPE}}(bb: \
             bb, position: o) }",
        );
        self.code.add("");
    }

    /// The positions of the fields in the vtable.
    fn gen_table_accessors(&mut self, def: &StructDef) {
        if def.fields.is_empty() {
            return;
        }
        self.code.add("private struct {{TABLEOFFSET}} {");
        self.indent();
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            self.code.set("OFFSET_NAME", self.namer.variable(field));
            self.code.set("OFFSET_VALUE", field.offset.to_string());
            self.code
                .add("static let {{OFFSET_NAME}}: VOffset = {{OFFSET_VALUE}}");
        }
        self.outdent();
        self.code.add("}");
        self.code.add("");
    }

    // -- Verifier ----------------------------------------------------------

    fn gen_verifier(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        self.code.add(
            "{{ACCESS_TYPE}} static func verify<T>(_ verifier: inout Verifier, at position: Int, \
             of type: T.Type) throws where T: Verifiable {",
        );
        self.indent();
        self.code
            .add("var _v = try verifier.visitTable(at: position)");
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            self.code.set("FIELDVAR", self.namer.variable(field));
            self.code.set("OFFSET", self.namer.field(field));
            self.code.set("ISREQUIRED", field.is_required().to_string());
            if self.idl.is_union(&field.ty) {
                self.gen_union_verifier(field)?;
                continue;
            }
            self.code.set("VALUETYPE", self.verifier_type(&field.ty)?);
            self.code.add(
                "try _v.visit(field: {{TABLEOFFSET}}.{{OFFSET}}, fieldName: \"{{FIELDVAR}}\", \
                 required: {{ISREQUIRED}}, type: {{VALUETYPE}}.self)",
            );
        }
        self.code.add("_v.finish()");
        self.outdent();
        self.code.add("}");
        Ok(())
    }

    fn gen_union_verifier(&mut self, field: &FieldDef) -> Result<(), CodeGenError> {
        let is_vector = field.ty.is_series();
        // The discriminator is verified together with the value.
        if field.ty.base_type == BaseType::UType || field.ty.element == BaseType::UType {
            return Ok(());
        }
        let idl = self.idl;
        let union_def = idl.type_enum(&field.ty).ok_or_else(|| {
            CodeGenError::Internal(format!("field '{}' has no union", field.name()))
        })?;
        let name = self.namer.namespaced_type(&union_def.def);
        self.code.set("VALUETYPE", name);
        let function = if is_vector {
            "visitUnionVector"
        } else {
            "visit"
        };
        self.code.set("FUNCTION_NAME", function);
        self.code.add(
            "try _v.{{FUNCTION_NAME}}(unionKey: {{TABLEOFFSET}}.{{OFFSET}}Type, unionField: \
             {{TABLEOFFSET}}.{{OFFSET}}, unionKeyName: \"{{FIELDVAR}}Type\", fieldName: \
             \"{{FIELDVAR}}\", required: {{ISREQUIRED}}, completion: { (verifier, key: \
             {{VALUETYPE}}, pos) in",
        );
        self.indent();
        self.code.add("switch key {");
        for val in &union_def.vals {
            let ty = self.gen_type(&val.union_type)?;
            self.code.set("KEY", self.variant(val));
            self.code.add("case .{{KEY}}:");
            self.indent();
            match val.union_type.base_type {
                BaseType::None => self.code.add("break // NOTE - SWIFT doesnt support none"),
                _ => {
                    self.code
                        .set("MAINTYPE", self.nested_verifier_type(&val.union_type)?);
                    self.code.set("VALUETYPE", ty);
                    self.code
                        .add("try {{MAINTYPE}}.verify(&verifier, at: pos, of: {{VALUETYPE}}.self)");
                }
            }
            self.outdent();
        }
        self.code.add("}");
        self.outdent();
        self.code.add("})");
        Ok(())
    }

    fn verifier_type(&self, ty: &Type) -> Result<String, CodeGenError> {
        if !ty.is_series() {
            return self.nested_verifier_type(ty);
        }
        let element = ty.vector_type();
        Ok(format!(
            "ForwardOffset<Vector<{}, {}>>",
            self.nested_verifier_type(&element)?,
            self.gen_type(&element)?
        ))
    }

    fn nested_verifier_type(&self, ty: &Type) -> Result<String, CodeGenError> {
        let name = self.gen_type(ty)?;
        Ok(if ty.base_type.is_scalar() || self.idl.is_struct(ty) {
            name
        } else {
            format!("ForwardOffset<{name}>")
        })
    }
}
