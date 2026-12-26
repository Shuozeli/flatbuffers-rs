//! Sorting and binary search of vectors of tables with a key.
//!
//! This differs from upstream, which compares strings as signed bytes and
//! reads a key that was left out, because it is the default, from the wrong
//! place.

use super::super::model::{FieldDef, StructDef};
use super::{basic_type, Generator};
use crate::codegen::CodeGenError;

impl Generator<'_> {
    pub(super) fn gen_key_functions(
        &mut self,
        def: &StructDef,
        key: &FieldDef,
    ) -> Result<(), CodeGenError> {
        self.code.set("FIELDVAR", self.namer.variable(key));
        self.code.set("OFFSET", key.offset.to_string());
        self.code.set("TYPE", self.gen_type(&key.ty)?);

        let function = self.namer.method2("sort_vector_of", def);
        self.code.add(format!(
            "{{{{ACCESS_TYPE}}}} static func {function}(offsets:[Offset], _ fbb: inout \
             FlatBufferBuilder) -> Offset {{"
        ));
        self.indent();
        if key.ty.is_string() {
            self.gen_string_sort();
        } else {
            // Enums cannot be compared, their values can.
            self.code.set("KEYTYPE", basic_type(key.ty.base_type));
            self.gen_scalar_sort();
        }
        self.code.add("return fbb.createVector(ofOffsets: off)");
        self.outdent();
        self.code.add("}");
        self.gen_lookup(key);
        Ok(())
    }

    fn gen_string_sort(&mut self) {
        self.code
            .add("let keys = offsets.map { offset -> [UInt8] in");
        self.indent();
        self.code
            .add("let position = Table.offset(Int32(offset.o), vOffset: {{OFFSET}}, fbb: &fbb)");
        self.code
            .add("let start = position + fbb.read(def: Int32.self, position: Int(position))");
        self.code
            .add("let count = fbb.read(def: Int32.self, position: Int(start))");
        self.code.add(
            "return (0..<count).map { fbb.read(def: UInt8.self, position: Int(start + 4 + $0)) }",
        );
        self.outdent();
        self.code.add("}");
        self.code.add(
            "let off = zip(keys, offsets).sorted { $0.0.lexicographicallyPrecedes($1.0) }.map { \
             $0.1 }",
        );
    }

    /// This is upstream's code. It needs the key in every table, which
    /// `gen_field_writer` sees to.
    fn gen_scalar_sort(&mut self) {
        let read = |index: usize| {
            format!(
                "fbb.read(def: {{{{KEYTYPE}}}}.self, position: Int(Table.offset(Int32(${index}.o), \
                 vOffset: {{{{OFFSET}}}}, fbb: &fbb)))"
            )
        };
        self.code.add("var off = offsets");
        self.code
            .add(format!("off.sort {{ {} < {} }} ", read(0), read(1)));
    }

    fn gen_lookup(&mut self, key: &FieldDef) {
        self.code.add(
            "fileprivate static func lookupByKey(vector: Int32, key: {{TYPE}}, fbb: ByteBuffer) \
             -> {{STRUCTNAME}}? {",
        );
        self.indent();
        // The accessor also handles keys that a writer left out as default.
        let (value, after, before) = if key.ty.is_string() {
            self.code.add("let key = key.utf8.map { $0 }");
            (
                "({{STRUCTNAME}}(fbb, o: tableOffset).{{FIELDVAR}}SegmentArray as [UInt8]?) ?? []",
                "key.lexicographicallyPrecedes(value)",
                "value.lexicographicallyPrecedes(key)",
            )
        } else if key.ty.is_enum() {
            self.code.add("let key = key.rawValue");
            (
                "{{STRUCTNAME}}(fbb, o: tableOffset).{{FIELDVAR}}.rawValue",
                "value > key",
                "value < key",
            )
        } else {
            (
                "{{STRUCTNAME}}(fbb, o: tableOffset).{{FIELDVAR}}",
                "value > key",
                "value < key",
            )
        };
        self.code
            .add("var span = fbb.read(def: Int32.self, position: Int(vector - 4))");
        self.code.add("var start: Int32 = 0");
        self.code.add("while span != 0 {");
        self.indent();
        self.code.add("var middle = span / 2");
        self.code
            .add("let tableOffset = Table.indirect(vector + 4 * (start + middle), fbb)");
        self.code.add("let comp: Int32");
        self.code.add(format!("let value = {value}"));
        self.code.add(format!("if {after} {{"));
        self.gen_indented(&["comp = 1"]);
        self.code.add(format!("}} else if {before} {{"));
        self.gen_indented(&["comp = -1"]);
        self.code.add("} else {");
        self.gen_indented(&["comp = 0"]);
        self.code.add("}");
        self.code.add("if comp > 0 {");
        self.gen_indented(&["span = middle"]);
        self.code.add("} else if comp < 0 {");
        self.gen_indented(&["middle += 1", "start += middle", "span -= middle"]);
        self.code.add("} else {");
        self.gen_indented(&["return {{STRUCTNAME}}(fbb, o: tableOffset)"]);
        self.code.add("}");
        self.outdent();
        self.code.add("}");
        self.code.add("return nil");
        self.outdent();
        self.code.add("}");
    }

    fn gen_indented(&mut self, lines: &[&str]) {
        self.indent();
        for line in lines {
            self.code.add(*line);
        }
        self.outdent();
    }
}
