//! Structs: a type with the exact memory layout, and one that reads and
//! writes the struct in place in a buffer.

use super::super::model::{FieldDef, StructDef, Type};
use super::{
    basic_type, gen_constructor, gen_enum_constructor, gen_reader, gen_reader_main_body,
    swift_constant, Generator, MUTABLE, VALIDATE_FUNC,
};
use crate::codegen::CodeGenError;

/// What the scalar elements of a new array hold.
fn zero_element(element: &Type) -> &'static str {
    if element.base_type.is_bool() {
        "false"
    } else if element.base_type.is_float() {
        "0.0"
    } else {
        "0"
    }
}

impl Generator<'_> {
    pub(super) fn gen_struct_reader(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        self.set_access_type(def.def.attributes.has("private"));
        self.gen_comment(&def.def.doc_comment);
        let name = self.namer.namespaced_type(&def.def);
        self.code.set("STRUCTNAME", name);
        self.gen_os_version_checks();
        self.code.add(
            "{{ACCESS_TYPE}} struct {{STRUCTNAME}}: NativeStruct, FlatbuffersVectorInitializable, \
             Verifiable, FlatbuffersInitializable\\",
        );
        if self.opts.generate_object_based_api {
            self.code.add(", NativeObject\\");
        }
        self.code.add(" {");
        self.code.add("");
        self.indent();
        self.code.add(VALIDATE_FUNC);
        self.code.add("");
        self.gen_struct_storage(def)?;
        if self.opts.generate_object_based_api {
            self.gen_struct_object_constructor(def);
        }
        self.gen_struct_getters(def)?;
        self.code.add("");
        self.code.add(
            "{{ACCESS_TYPE}} static func verify<T>(_ verifier: inout Verifier, at position: Int, \
             of type: T.Type) throws where T: Verifiable {",
        );
        self.indent();
        self.code
            .add("try verifier.inBuffer(position: position, of: {{STRUCTNAME}}.self)");
        self.outdent();
        self.code.add("}");
        self.outdent();
        self.code.add("}\n");
        if self.opts.gen_json_coders {
            self.gen_json_encoding(def)?;
        }
        Ok(())
    }

    /// The stored properties and the constructors that fill them.
    fn gen_struct_storage(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        let mut padding_id = 0;
        let mut parameters = Vec::new();
        let mut main_constructor = Vec::new();
        let mut base_constructor = Vec::new();
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            let single = if field.ty.is_array() {
                field.ty.vector_type()
            } else {
                field.ty
            };
            let field_var = self.namer.variable(field);
            let ty = self.gen_type(&field.ty)?;
            let is_enum = single.is_enum();
            // Upstream sets this for single enums only, so that the elements
            // of an enum array get no type, or that of an earlier field.
            let stored = if is_enum {
                basic_type(single.base_type)
            } else {
                &ty
            };
            let zero = if self.idl.is_struct(&single) {
                format!("{ty}()")
            } else if field.ty.is_array() {
                zero_element(&single).to_string()
            } else {
                swift_constant(field)
            };
            self.gen_comment(&field.def.doc_comment);
            if field.ty.is_array() {
                let array = format!("InlineArray<{}, {stored}>", field.ty.fixed_length);
                self.code.add(format!("private var _{field_var}: {array}"));
                main_constructor.push(format!("_{field_var} = {field_var}"));
                base_constructor.push(format!("_{field_var} = InlineArray(repeating: {zero})"));
                parameters.push(format!("{field_var}: {array}"));
            } else {
                let value = if is_enum { ".value" } else { "" };
                self.code.add(format!("private var _{field_var}: {stored}"));
                main_constructor.push(format!("_{field_var} = {field_var}{value}"));
                base_constructor.push(format!("_{field_var} = {zero}"));
                parameters.push(format!("{field_var}: {ty}"));
            }
            self.gen_padding(field, &mut padding_id);
        }
        self.code.add("");
        self.code
            .add("{{ACCESS_TYPE}} init(_ bb: ByteBuffer, o: Int32) {");
        self.indent();
        self.code
            .add("self = bb.read(def: Self.self, position: Int(o))");
        self.outdent();
        self.code.add("}\n");
        self.build_object_constructor(&main_constructor, &parameters.join(", "));
        self.build_object_constructor(&base_constructor, "");
        Ok(())
    }

    /// Explicit padding members, so that Swift's layout is that of the buffer.
    fn gen_padding(&mut self, field: &FieldDef, padding_id: &mut usize) {
        for bytes in [1, 2, 4, 8] {
            if field.padding & bytes != 0 {
                self.code.add(format!(
                    "private var padding{padding_id}__: UInt{} = 0",
                    bytes * 8
                ));
                *padding_id += 1;
            }
        }
    }

    fn gen_struct_getters(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            self.code.set("FIELDVAR", self.namer.variable(field));
            self.code.set("VALUETYPE", self.gen_type(&field.ty)?);
            self.gen_comment(&field.def.doc_comment);
            if field.ty.is_array() {
                self.code
                    .set("FIXEDLENGTH", field.ty.fixed_length.to_string());
                if field.ty.vector_type().is_enum() {
                    self.code.add(
                        "{{ACCESS_TYPE}} var {{FIELDVAR}}: InlineArray<{{FIXEDLENGTH}}, \
                         {{VALUETYPE}}> { InlineArray { {{VALUETYPE}}(rawValue: \
                         _{{FIELDVAR}}[$0])! } }",
                    );
                } else {
                    self.code.add(
                        "{{ACCESS_TYPE}} var {{FIELDVAR}}: InlineArray<{{FIXEDLENGTH}}, \
                         {{VALUETYPE}}> { _{{FIELDVAR}} }",
                    );
                }
            } else if field.ty.is_enum() {
                self.code
                    .add(gen_reader_main_body("") + "{{VALUETYPE}}(rawValue: _{{FIELDVAR}})! }");
            } else {
                self.code.add(gen_reader_main_body("") + "_{{FIELDVAR}} }");
            }
        }
        Ok(())
    }

    pub(super) fn gen_mutable_struct_reader(
        &mut self,
        def: &StructDef,
    ) -> Result<(), CodeGenError> {
        self.gen_object_header(def);
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            self.code.set("FIELDVAR", self.namer.variable(field));
            self.code.set("VALUETYPE", self.gen_type(&field.ty)?);
            self.code.set("OFFSET", field.offset.to_string());
            if field.ty.is_array() {
                self.gen_array_accessor(field);
            } else if field.ty.is_enum() {
                self.code.set("BASEVALUE", basic_type(field.ty.base_type));
                self.code.add(format!(
                    "{}return {}?? {} }}",
                    gen_reader_main_body(""),
                    gen_enum_constructor("{{OFFSET}}"),
                    self.enum_default_value(field)?
                ));
            } else if field.is_scalar() {
                self.code.add(format!(
                    "{}return {} }}",
                    gen_reader_main_body(""),
                    gen_reader("VALUETYPE", "{{OFFSET}}")
                ));
            } else {
                self.code
                    .set("VALUETYPE", self.gen_type(&field.ty)? + MUTABLE);
                self.code.add(format!(
                    "{}return {}",
                    gen_reader_main_body(""),
                    gen_constructor("{{ACCESS}}.position + {{OFFSET}}")
                ));
            }
            if self.opts.mutable_buffer && field.is_scalar() {
                self.code
                    .add(Self::gen_mutate("{{OFFSET}}", "", field.ty.is_enum()));
            }
        }

        if self.opts.generate_object_based_api {
            let name = self.namer.namespaced_type(&def.def);
            self.gen_object_extension_header(&name);
            self.code.add("return builder.create(struct: obj)");
            self.outdent();
            self.code.add("}");
        }
        self.outdent();
        self.code.add("}\n");
        Ok(())
    }

    fn gen_array_accessor(&mut self, field: &FieldDef) {
        let element = field.ty.vector_type();
        let is_struct = self.idl.is_struct(&element);
        self.code
            .set("SIZE", self.idl.inline_size(&element).to_string());
        self.code
            .set("MUTABLE", if is_struct { MUTABLE } else { "" });
        self.code
            .set("FIXEDLENGTH", field.ty.fixed_length.to_string());
        self.code.add(
            "{{ACCESS_TYPE}} var {{FIELDVAR}}: FlatbufferVector<{{VALUETYPE}}{{MUTABLE}}> \
             { return {{ACCESS}}.vector(at: {{OFFSET}}, count: {{FIXEDLENGTH}}, size: {{SIZE}}) }",
        );
        if self.opts.mutable_buffer && !is_struct {
            let raw = if element.is_enum() { ".rawValue" } else { "" };
            self.code.set("IS_RAW", raw);
            self.code.add(
                "@discardableResult {{ACCESS_TYPE}} func mutate({{FIELDVAR}}: {{VALUETYPE}}, at \
                 index: Int32) -> Bool { return {{ACCESS}}.mutate({{FIELDVAR}}{{IS_RAW}}, index: \
                 {{OFFSET}} + (index * {{SIZE}})) }",
            );
        }
    }
}
