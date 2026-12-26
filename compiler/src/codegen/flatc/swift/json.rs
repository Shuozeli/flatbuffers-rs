//! `Encodable` conformance of structs and tables (`--gen-json-emit`).

use super::super::model::{BaseType, FieldDef, StructDef};
use super::{swift_constant, Generator};
use crate::codegen::CodeGenError;

impl Generator<'_> {
    /// Extends the type last set as `STRUCTNAME`.
    pub(super) fn gen_json_encoding(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        self.gen_os_version_checks();
        self.code.add("extension {{STRUCTNAME}}: Encodable {");
        self.indent();
        let has_fields = def.fields.iter().any(|field| !field.deprecated);
        if has_fields {
            self.gen_coding_keys(def);
            self.code.add("");
        }
        self.code
            .add("{{ACCESS_TYPE}} func encode(to encoder: Encoder) throws {");
        self.indent();
        if has_fields {
            self.gen_encoder_body(def)?;
        }
        self.outdent();
        self.code.add("}");
        self.outdent();
        self.code.add("}");
        self.code.add("");
        Ok(())
    }

    fn gen_coding_keys(&mut self, def: &StructDef) {
        self.code.add("enum CodingKeys: String, CodingKey {");
        self.indent();
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            self.code.set("RAWVALUENAME", field.name());
            self.code.set("FIELDVAR", self.namer.variable(field));
            self.code.add("case {{FIELDVAR}} = \"{{RAWVALUENAME}}\"");
        }
        self.outdent();
        self.code.add("}");
    }

    fn gen_encoder_body(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        self.code
            .add("var container = encoder.container(keyedBy: CodingKeys.self)");
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            let ty = &field.ty;
            self.code.set("FIELDVAR", self.namer.variable(field));
            self.code.set("CONSTANT", swift_constant(field));
            // Fields that equal their default are left out.
            let is_conditional = ty.base_type.is_scalar() && !field.is_optional();
            if is_conditional {
                if ty.is_enum() {
                    self.code.set("CONSTANT", self.enum_default_value(field)?);
                    self.code.add("if {{FIELDVAR}} != {{CONSTANT}} {");
                } else if swift_constant(field) == ".nan" {
                    self.code.add("if !{{FIELDVAR}}.isNaN {");
                } else {
                    self.code.add("if {{FIELDVAR}} != {{CONSTANT}} {");
                }
                self.indent();
            }

            if self.idl.is_union(ty) && !ty.is_enum() {
                self.gen_union_encoder(field)?;
            } else if ty.is_array() {
                self.code.add(
                    "var {{FIELDVAR}}Container = container.nestedUnkeyedContainer(forKey: \
                     .{{FIELDVAR}})",
                );
                self.code
                    .add("for index in {{FIELDVAR}}.startIndex..<{{FIELDVAR}}.endIndex {");
                self.indent();
                self.code
                    .add("try {{FIELDVAR}}Container.encode({{FIELDVAR}}[index])");
                self.outdent();
                self.code.add("}");
            } else {
                self.code
                    .add("try container.encodeIfPresent({{FIELDVAR}}, forKey: .{{FIELDVAR}})");
            }

            if is_conditional {
                self.outdent();
                self.code.add("}");
            }
        }
        Ok(())
    }

    fn gen_union_encoder(&mut self, field: &FieldDef) -> Result<(), CodeGenError> {
        let is_vector = field.ty.is_series();
        // The discriminators of a vector are written with its values.
        if is_vector && field.ty.element == BaseType::UType {
            return Ok(());
        }
        if is_vector {
            // As upstream, this only compiles for a field called `characters`;
            // `checks::option_warnings` reports the others.
            self.code
                .add("try container.encode({{FIELDVAR}}Type, forKey: .charactersType)");
            self.code.add(
                "var contentEncoder = container.nestedUnkeyedContainer(forKey: .{{FIELDVAR}})",
            );
            self.code.add("let _{{FIELDVAR}} = {{FIELDVAR}}Type");
            self.code
                .add("for index in _{{FIELDVAR}}.startIndex..<_{{FIELDVAR}}.endIndex {");
            self.indent();
            self.code.add("switch _{{FIELDVAR}}[index] {");
        } else {
            self.code.add("switch {{FIELDVAR}}Type {");
        }
        let idl = self.idl;
        for val in idl
            .type_enum(&field.ty)
            .into_iter()
            .flat_map(|def| &def.vals)
        {
            if val.union_type.base_type == BaseType::None {
                continue;
            }
            self.code.set("KEY", self.variant(val));
            self.code.set("VALUETYPE", self.gen_type(&val.union_type)?);
            self.code.add("case .{{KEY}}:");
            self.indent();
            if is_vector {
                self.code
                    .add("let _v = {{FIELDVAR}}(at: Int32(index), type: {{VALUETYPE}}.self)");
                self.code.add("try contentEncoder.encode(_v)");
            } else {
                self.code
                    .add("let _v = {{FIELDVAR}}(type: {{VALUETYPE}}.self)");
                self.code
                    .add("try container.encodeIfPresent(_v, forKey: .{{FIELDVAR}})");
            }
            self.outdent();
        }
        self.code.add("default: break;");
        self.code.add("}");
        if is_vector {
            self.outdent();
            self.code.add("}");
        }
        Ok(())
    }
}
