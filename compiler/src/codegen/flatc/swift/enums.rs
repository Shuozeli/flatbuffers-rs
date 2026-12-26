//! Enums and unions.

use super::super::model::{BaseType, EnumDef};
use super::{basic_type, Generator, MUTABLE};
use crate::codegen::CodeGenError;

impl Generator<'_> {
    pub(super) fn gen_enum(&mut self, def: &EnumDef) -> Result<(), CodeGenError> {
        let kind = if def.is_union {
            "UnionEnum"
        } else {
            "Enum, Verifiable"
        };
        self.code.set("ENUM_TYPE", kind);
        self.set_access_type(def.def.attributes.has("private"));
        let name = self.namer.namespaced_type(&def.def);
        self.code.set("ENUM_NAME", name);
        self.code
            .set("BASE_TYPE", basic_type(def.underlying_type.base_type));
        self.gen_comment(&def.def.doc_comment);
        self.code.add(
            "{{ACCESS_TYPE}} enum {{ENUM_NAME}}: {{BASE_TYPE}}, FlatbuffersVectorInitializable, \
             {{ENUM_TYPE}} {",
        );
        self.indent();
        self.code.add("{{ACCESS_TYPE}} typealias T = {{BASE_TYPE}}");
        if def.is_union {
            self.code.add("");
            self.code.add("{{ACCESS_TYPE}} init?(value: T) {");
            self.indent();
            self.code.add("self.init(rawValue: value)");
            self.outdent();
            self.code.add("}\n");
        }
        self.code.add(
            "{{ACCESS_TYPE}} static var byteSize: Int { return MemoryLayout<{{BASE_TYPE}}>.size }",
        );
        self.code
            .add("{{ACCESS_TYPE}} var value: {{BASE_TYPE}} { return self.rawValue }");
        for val in &def.vals {
            self.code.set("KEY", self.variant(val));
            self.code.set("VALUE", def.value_text(val));
            self.gen_comment(&val.doc_comment);
            self.code.add("case {{KEY}} = {{VALUE}}");
        }
        self.code.add("");
        for (label, val) in [("max", def.max_value()), ("min", def.min_value())] {
            let val = val.ok_or_else(|| {
                CodeGenError::Internal(format!("enum '{}' has no values", def.name()))
            })?;
            self.code.set("KEY", self.variant(val));
            self.code.add(format!(
                "{{{{ACCESS_TYPE}}}} static var {label}: {{{{ENUM_NAME}}}} {{ return .{{{{KEY}}}} }}"
            ));
        }
        self.outdent();
        self.code.add("}\n");
        if self.opts.gen_json_coders {
            self.enum_encoder(def);
        }
        self.code.add("");
        if self.opts.generate_object_based_api && def.is_union {
            self.gen_union_object(def)?;
        }
        Ok(())
    }

    /// The type that holds a union value in the object API.
    fn gen_union_object(&mut self, def: &EnumDef) -> Result<(), CodeGenError> {
        self.code.add("{{ACCESS_TYPE}} struct {{ENUM_NAME}}Union {");
        self.indent();
        self.code.add("{{ACCESS_TYPE}} var type: {{ENUM_NAME}}");
        self.code.add("{{ACCESS_TYPE}} var value: NativeObject?");
        self.code
            .add("{{ACCESS_TYPE}} init(_ v: NativeObject?, type: {{ENUM_NAME}}) {");
        self.indent();
        self.code.add("self.type = type");
        self.code.add("self.value = v");
        self.outdent();
        self.code.add("}");
        self.code
            .add("{{ACCESS_TYPE}} func pack(builder: inout FlatBufferBuilder) -> Offset {");
        self.indent();
        self.code.add("switch type {");
        for val in &def.vals {
            if val.union_type.base_type == BaseType::None {
                continue;
            }
            let mutable = if self.idl.is_struct(&val.union_type) {
                MUTABLE
            } else {
                ""
            };
            let packer = self.gen_type(&val.union_type)? + mutable;
            let object = self.gen_object_type(&val.union_type)?;
            self.code.add(format!("case .{}:", self.variant(val)));
            self.indent();
            self.code.add(format!("var __obj = value as? {object}"));
            self.code
                .add(format!("return {packer}.pack(&builder, obj: &__obj)"));
            self.outdent();
        }
        self.code.add("default: return Offset()");
        self.code.add("}");
        self.outdent();
        self.code.add("}");
        self.outdent();
        self.code.add("}");
        Ok(())
    }

    fn enum_encoder(&mut self, def: &EnumDef) {
        self.code.add("extension {{ENUM_NAME}}: Encodable {");
        self.indent();
        self.code
            .add("{{ACCESS_TYPE}} func encode(to encoder: Encoder) throws {");
        self.indent();
        self.code
            .add("var container = encoder.singleValueContainer()");
        self.code.add("switch self {");
        for val in &def.vals {
            self.code.set("KEY", self.variant(val));
            self.code.set("RAWKEY", val.name.as_str());
            self.code
                .add("case .{{KEY}}: try container.encode(\"{{RAWKEY}}\")");
        }
        self.code.add("}");
        self.outdent();
        self.code.add("}");
        self.outdent();
        self.code.add("}");
    }
}
