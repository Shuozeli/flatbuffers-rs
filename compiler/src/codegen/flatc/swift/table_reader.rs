//! The accessors of a table.

use super::super::model::{BaseType, FieldDef, StructDef};
use super::{
    basic_type, gen_constructor, gen_enum_constructor, gen_reader, gen_reader_main_body,
    string_literal, swift_constant, Generator, GEN_OFFSET, MUTABLE,
};
use crate::codegen::CodeGenError;

impl Generator<'_> {
    pub(super) fn gen_table_reader(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            self.code.set("FIELDVAR", self.namer.variable(field));
            self.code.set("VALUETYPE", self.gen_type(&field.ty)?);
            self.code.set("OFFSET", self.namer.constant(field));
            self.gen_comment(&field.def.doc_comment);
            if field.is_scalar() {
                self.gen_scalar_reader(field)?;
            } else {
                self.gen_offset_reader(field)?;
            }
        }
        Ok(())
    }

    fn gen_scalar_reader(&mut self, field: &FieldDef) -> Result<(), CodeGenError> {
        let is_enum = field.ty.is_enum();
        let optional = if field.is_optional() { "?" } else { "" };
        let default = if field.is_optional() {
            "nil".to_string()
        } else if is_enum {
            self.enum_default_value(field)?
        } else {
            swift_constant(field)
        };
        let value = if is_enum {
            self.code.set("BASEVALUE", basic_type(field.ty.base_type));
            format!("{}?? {default}", gen_enum_constructor("o"))
        } else {
            gen_reader("VALUETYPE", "o")
        };
        self.code.add(format!(
            "{}{GEN_OFFSET}return o == 0 ? {default} : {value} }}",
            gen_reader_main_body(optional)
        ));
        if self.opts.mutable_buffer && !self.idl.is_union(&field.ty) {
            self.code.add(Self::gen_mutate("o", GEN_OFFSET, is_enum));
        }
        Ok(())
    }

    fn gen_offset_reader(&mut self, field: &FieldDef) -> Result<(), CodeGenError> {
        let (mark, absent) = if field.is_required() {
            ("!", "return ")
        } else {
            ("?", "return o == 0 ? {{CONSTANT}} : ")
        };
        self.code.set("CONSTANT", "nil");
        let main_body = format!("{}{GEN_OFFSET}{absent}", gen_reader_main_body(mark));
        match field.ty.base_type {
            BaseType::Struct if self.idl.is_struct(&field.ty) => {
                self.code.add(
                    main_body.clone() + "{{ACCESS}}.readBuffer(of: {{VALUETYPE}}.self, at: o) }",
                );
                let mutable = self
                    .namer
                    .variable2("mutable", self.namer.field(field).as_str());
                self.code.set("FIELDVAR", mutable);
                self.code
                    .set("VALUETYPE", self.gen_type(&field.ty)? + MUTABLE);
                self.code
                    .add(main_body + &gen_constructor("o + {{ACCESS}}.position"));
            }
            BaseType::Struct => self
                .code
                .add(main_body + &gen_constructor("{{ACCESS}}.indirect(o + {{ACCESS}}.position)")),
            BaseType::String => {
                if field.is_default() {
                    // The template of the value is expanded only once, so the
                    // text may hold anything.
                    self.code.set("CONSTANT", string_literal(&field.constant));
                }
                self.code.add(main_body + "{{ACCESS}}.string(at: o) }");
                self.code.add(format!(
                    "{{{{ACCESS_TYPE}}}} var {{{{FIELDVAR}}}}SegmentArray: [UInt8]{mark} {{ return \
                     {{{{ACCESS}}}}.getVector(at: {{{{TABLEOFFSET}}}}.{{{{OFFSET}}}}) }}"
                ));
            }
            BaseType::Vector | BaseType::Array => self.gen_vector_reader(field)?,
            BaseType::Union => self.code.add(format!(
                "{{{{ACCESS_TYPE}}}} func {{{{FIELDVAR}}}}<T: FlatbuffersInitializable>(type: \
                 T.Type) -> T{mark} {{ {GEN_OFFSET}{absent}{{{{ACCESS}}}}.union(o) }}"
            )),
            _ => {
                return Err(CodeGenError::Internal(format!(
                    "field '{}' has an unexpected type",
                    field.name()
                )))
            }
        }
        Ok(())
    }

    fn gen_vector_reader(&mut self, field: &FieldDef) -> Result<(), CodeGenError> {
        let element = field.ty.vector_type();
        self.code
            .set("SIZE", self.idl.inline_size(&element).to_string());
        if element.is_string() {
            self.code.set("VALUETYPE", "String?");
        }
        if element.base_type == BaseType::Union {
            self.code.add(
                "{{ACCESS_TYPE}} var {{FIELDVAR}}: UnionFlatbufferVector { return \
                 {{ACCESS}}.unionVector(at: {{TABLEOFFSET}}.{{OFFSET}}, byteSize: {{SIZE}}) }",
            );
            self.code.add(format!(
                "{{{{ACCESS_TYPE}}}} func {{{{FIELDVAR}}}}<T: FlatbuffersInitializable>(at index: \
                 Int32, type: T.Type) -> T? {{ {GEN_OFFSET}return o == 0 ? nil : \
                 {{{{ACCESS}}}}.directUnion({{{{ACCESS}}}}.vector(at: o) + index * {{{{SIZE}}}}) }}"
            ));
            return Ok(());
        }
        self.code.add(
            "{{ACCESS_TYPE}} var {{FIELDVAR}}: FlatbufferVector<{{VALUETYPE}}> { return \
             {{ACCESS}}.vector(at: {{TABLEOFFSET}}.{{OFFSET}}, byteSize: {{SIZE}}) }",
        );

        if element.base_type.is_scalar() && !element.is_enum() {
            if self.opts.mutable_buffer {
                self.code.add(format!(
                    "{{{{ACCESS_TYPE}}}} func mutate({{{{FIELDVAR}}}}: {{{{VALUETYPE}}}}, at \
                     index: Int32) -> Bool {{ {GEN_OFFSET}return \
                     {{{{ACCESS}}}}.directMutate({{{{FIELDVAR}}}}, index: \
                     {{{{ACCESS}}}}.vector(at: o) + index * {{{{SIZE}}}}) }}"
                ));
            }
            self.gen_unsafe_buffer_pointer(field);
        } else if self.idl.is_struct(&element) {
            self.code
                .set("FIELDVAR", self.namer.method2("mutable", field));
            self.code.add(
                "{{ACCESS_TYPE}} var {{FIELDVAR}}: FlatbufferVector<{{VALUETYPE}}_Mutable> { \
                 return {{ACCESS}}.vector(at: {{TABLEOFFSET}}.{{OFFSET}}, byteSize: {{SIZE}}) }",
            );
            self.gen_unsafe_buffer_pointer(field);
        } else if self.idl.is_table(&element) {
            let idl = self.idl;
            let key = idl.type_struct(&element).and_then(|def| {
                def.fields
                    .iter()
                    .find(|field| field.key && !field.deprecated)
            });
            if let Some(key) = key {
                self.gen_by_key_function(key)?;
            }
        }
        Ok(())
    }

    fn gen_unsafe_buffer_pointer(&mut self, field: &FieldDef) {
        self.code.set(
            "functionName",
            self.namer.variable2("withUnsafePointerTo", field),
        );
        self.code.add(
            "{{ACCESS_TYPE}} func {{functionName}}<T>(_ body: (UnsafeRawBufferPointer, Int) \
             throws -> T) rethrows -> T? { return try {{ACCESS}}.withUnsafePointerToSlice(at: \
             {{TABLEOFFSET}}.{{OFFSET}}, body: body) }",
        );
    }

    fn gen_by_key_function(&mut self, key: &FieldDef) -> Result<(), CodeGenError> {
        self.code.set("TYPE", self.gen_type(&key.ty)?);
        self.code.add(format!(
            "{{{{ACCESS_TYPE}}}} func {{{{FIELDVAR}}}}By(key: {{{{TYPE}}}}) -> {{{{VALUETYPE}}}}? \
             {{ {GEN_OFFSET}return o == 0 ? nil : {{{{VALUETYPE}}}}.lookupByKey(vector: \
             {{{{ACCESS}}}}.vector(at: o), key: key, fbb: {{{{ACCESS}}}}.bb) }}"
        ));
        Ok(())
    }
}
