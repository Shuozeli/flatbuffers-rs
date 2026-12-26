//! The functions that write a table.

use super::super::model::{FieldDef, StructDef};
use super::{swift_constant, Generator};
use crate::codegen::CodeGenError;

impl Generator<'_> {
    pub(super) fn gen_table_writer(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        self.code
            .set("NUMBEROFFIELDS", def.fields.len().to_string());
        self.code.add(
            "{{ACCESS_TYPE}} static func start{{SHORT_STRUCTNAME}}(_ fbb: inout \
             FlatBufferBuilder) -> UOffset { fbb.startTable(with: {{NUMBEROFFIELDS}}) }",
        );
        let mut body = Vec::new();
        let mut parameters = Vec::new();
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            let name = self.namer.field(field);
            let function = if field.ty.is_series() {
                "addVectorOf("
            } else {
                "add("
            };
            body.push(format!(
                "{{{{STRUCTNAME}}}}.{function}{name}: {name}, &fbb)"
            ));
            parameters.push(self.gen_field_writer(field, function)?);
        }
        self.gen_end(def);
        if !def.fields.is_empty() {
            self.gen_create(&parameters, &body);
        }
        let key = def
            .fields
            .iter()
            .find(|field| field.key && !field.deprecated);
        if let Some(key) = key {
            self.gen_key_functions(def, key)?;
        }
        Ok(())
    }

    fn gen_end(&mut self, def: &StructDef) {
        self.code.add(
            "{{ACCESS_TYPE}} static func end{{SHORT_STRUCTNAME}}(_ fbb: inout FlatBufferBuilder, \
             start: UOffset) -> Offset { let end = Offset(offset: fbb.endTable(at: start))\\",
        );
        let required: Vec<_> = def
            .fields
            .iter()
            .filter(|field| field.is_required() && !field.deprecated)
            .map(|field| field.offset.to_string())
            .collect();
        if !required.is_empty() {
            self.code.set("FIELDS", required.join(", "));
            self.code
                .add("; fbb.require(table: end, fields: [{{FIELDS}}])\\");
        }
        self.code.add("; return end }");
    }

    fn gen_create(&mut self, parameters: &[String], body: &[String]) {
        self.code
            .add("{{ACCESS_TYPE}} static func create{{SHORT_STRUCTNAME}}(");
        self.indent();
        if parameters.is_empty() {
            self.code.add("_ fbb: inout FlatBufferBuilder");
        } else {
            self.code.add("_ fbb: inout FlatBufferBuilder,");
            for (i, parameter) in parameters.iter().enumerate() {
                let comma = if i + 1 < parameters.len() { "," } else { "" };
                self.code.add(format!("{parameter}{comma}"));
            }
        }
        self.outdent();
        self.code.add(") -> Offset {");
        self.indent();
        self.code
            .add("let __start = {{STRUCTNAME}}.start{{SHORT_STRUCTNAME}}(&fbb)");
        for line in body {
            self.code.add(line);
        }
        self.code
            .add("return {{STRUCTNAME}}.end{{SHORT_STRUCTNAME}}(&fbb, start: __start)");
        self.outdent();
        self.code.add("}");
    }

    /// Returns the parameter for the function that writes the whole table.
    fn gen_field_writer(
        &mut self,
        field: &FieldDef,
        function: &str,
    ) -> Result<String, CodeGenError> {
        const BUILDER: &str = ", _ fbb: inout FlatBufferBuilder) { ";
        const POSITION: &str = "{{TABLEOFFSET}}.{{FIELDVAR}}) }";
        let name = self.namer.variable(field);
        let ty = self.gen_type(&field.ty)?;
        self.code.set("FIELDVAR", name.as_str());
        let head = format!("{{{{ACCESS_TYPE}}}} static func {function}{name}: ");

        if field.is_scalar() {
            let is_enum = field.ty.is_enum();
            let (mark, raw) = match (field.is_optional(), is_enum) {
                (true, true) => ("?", "?.rawValue"),
                (true, false) => ("?", ""),
                (false, true) => ("", ".rawValue"),
                (false, false) => ("", ""),
            };
            // A key is always written, because vectors are sorted and searched
            // by the stored key. Upstream leaves it out if it is the default.
            let default = if field.is_optional() || field.key {
                String::new()
            } else {
                format!(", def: {}", swift_constant(field))
            };
            // Upstream breaks the line after the default of a `bool`.
            let end = if field.ty.base_type.is_bool() && !default.is_empty() {
                ""
            } else {
                "\\"
            };
            self.code.add(format!(
                "{head}{ty}{mark}{BUILDER}fbb.add(element: {{{{FIELDVAR}}}}{raw}{default},{end}"
            ));
            self.code.add(format!(" at: {POSITION}"));
            let argument = if field.is_optional() {
                "nil".to_string()
            } else if is_enum {
                self.enum_default_value(field)?
            } else {
                swift_constant(field)
            };
            return Ok(format!("{name}: {ty}{mark} = {argument}"));
        }

        if self.idl.is_struct(&field.ty) {
            self.code.add(format!(
                "{head}{ty}?{BUILDER}guard let {{{{FIELDVAR}}}} = {{{{FIELDVAR}}}} else {{ return \
                 }}; fbb.create(struct: {{{{FIELDVAR}}}}, position: {POSITION}"
            ));
            let absent = if field.is_optional() { "? = nil" } else { "" };
            return Ok(format!("{name}: {ty}{absent}"));
        }

        self.code.add(format!(
            "{head}Offset{BUILDER}fbb.add(offset: {{{{FIELDVAR}}}}, at: {POSITION}"
        ));
        if self.idl.is_vector_of_struct(&field.ty) {
            let start = self.namer.method2("start_vector_of", name.as_str());
            self.code.add(format!(
                "{{{{ACCESS_TYPE}}}} static func {start}(_ size: Int, in builder: inout \
                 FlatBufferBuilder) {{"
            ));
            self.indent();
            self.code.add(format!(
                "builder.startVector(size * MemoryLayout<{ty}>.size, elementSize: \
                 MemoryLayout<{ty}>.alignment)"
            ));
            self.outdent();
            self.code.add("}");
        }
        let label = if field.ty.is_series() {
            "VectorOffset"
        } else {
            "Offset"
        };
        let absent = if field.is_required() {
            ""
        } else {
            " = Offset()"
        };
        Ok(format!("{name}{label} {name}: Offset{absent}"))
    }
}
