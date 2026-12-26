//! Readers and mutators of tables and structs.

use super::super::base::{gen_comment, TRIPLE_SLASH as COMMENT};
use super::super::model::{BaseType, FieldDef, StructDef};
use super::Generator;
use crate::codegen::CodeGenError;

/// The start of most table accessors: get and test the offset of the field.
fn offset_prefix(field: &FieldDef) -> String {
    format!(
        "{{\n\to := flatbuffers.UOffsetT(rcv._tab.Offset({}))\n\tif o != 0 {{\n",
        field.offset
    )
}

impl Generator<'_> {
    /// The functions for buffers with this table as root.
    pub(super) fn gen_root_functions(&mut self, def: &StructDef) {
        let name = self.namer.type_(def);
        let is_root = self.idl.root().is_some_and(|root| std::ptr::eq(root, def));
        let has_identifier = is_root && !self.idl.file_identifier.is_empty();
        if has_identifier {
            self.code.push_str(&format!(
                "const {name}Identifier = \"{}\"\n\n",
                self.idl.file_identifier
            ));
        }
        for (prefix, start, init) in [
            ("", "offset", "n+offset"),
            (
                "SizePrefixed",
                "offset+flatbuffers.SizeUint32",
                "n+offset+flatbuffers.SizeUint32",
            ),
        ] {
            self.code.push_str(&format!(
                "func Get{prefix}RootAs{name}(buf []byte, offset flatbuffers.UOffsetT) *{name} {{\n\
                 \tn := flatbuffers.GetUOffsetT(buf[{start}:])\n\
                 \tx := &{name}{{}}\n\
                 \tx.Init(buf, {init})\n\
                 \treturn x\n\
                 }}\n\n\
                 func Finish{prefix}{name}Buffer(builder *flatbuffers.Builder, offset flatbuffers.UOffsetT) {{\n"
            ));
            if has_identifier {
                self.code.push_str(&format!(
                    "\tidentifierBytes := []byte({name}Identifier)\n\
                     \tbuilder.Finish{prefix}WithFileIdentifier(offset, identifierBytes)\n\
                     }}\n\n\
                     func {prefix}{name}BufferHasIdentifier(buf []byte) bool {{\n\
                     \treturn flatbuffers.{prefix}BufferHasIdentifier(buf, {name}Identifier)\n\
                     }}\n\n"
                ));
            } else {
                self.code
                    .push_str(&format!("\tbuilder.Finish{prefix}(offset)\n}}\n\n"));
            }
        }
    }

    /// `Init`, to reuse an accessor object, and `Table`.
    pub(super) fn gen_init_and_table(&mut self, def: &StructDef) {
        let name = self.namer.type_(def);
        let table = if def.fixed { "_tab.Table" } else { "_tab" };
        self.code.push_str(&format!(
            "func (rcv *{name}) Init(buf []byte, i flatbuffers.UOffsetT) {{\n\
             \trcv._tab.Bytes = buf\n\
             \trcv._tab.Pos = i\n\
             }}\n\n\
             func (rcv *{name}) Table() flatbuffers.Table {{\n\
             \treturn rcv.{table}\n\
             }}\n\n"
        ));
    }

    pub(super) fn gen_struct_accessor(
        &mut self,
        def: &StructDef,
        field: &FieldDef,
    ) -> Result<(), CodeGenError> {
        gen_comment(&field.def.doc_comment, &mut self.code, &COMMENT, "");
        let ty = &field.ty;
        match ty.base_type {
            base_type if base_type.is_scalar() && def.fixed => self.scalar_of_struct(def, field),
            base_type if base_type.is_scalar() => self.scalar_of_table(def, field),
            BaseType::Struct if def.fixed => self.struct_of_struct(def, field),
            BaseType::Struct => self.struct_of_table(def, field),
            BaseType::String => self.string_field(def, field),
            BaseType::Union => self.union_field(def, field),
            BaseType::Vector if ty.element == BaseType::Struct => {
                let element = self.target(&field.def, ty)?;
                self.element_struct(def, field, element);
                // Upstream looks up tables only.
                if !element.fixed && element.has_key {
                    self.element_by_key(def, field, element);
                }
            }
            BaseType::Vector => self.element_value(def, field),
            _ => {
                return Err(super::unsupported(
                    &field.def,
                    "the field type is not supported",
                ))
            }
        }
        if ty.is_vector() {
            let receiver = self.receiver(def);
            let function = self.namer.function(field);
            let prefix = offset_prefix(field);
            self.code.push_str(&format!(
                "{receiver} {function}Length() int {prefix}\
                 \t\treturn rcv._tab.VectorLen(o)\n\t}}\n\
                 \treturn 0\n}}\n\n"
            ));
            if ty.element == BaseType::UChar {
                self.code.push_str(&format!(
                    "{receiver} {function}Bytes() []byte {prefix}\
                     \t\treturn rcv._tab.ByteVector(o + rcv._tab.Pos)\n\t}}\n\
                     \treturn nil\n}}\n\n"
                ));
            }
        }
        Ok(())
    }

    /// The receiver of a method.
    fn receiver(&self, def: &StructDef) -> String {
        format!("func (rcv *{})", self.namer.type_(def))
    }

    /// The receiver and the name of the accessor of a field.
    fn accessor(&self, def: &StructDef, field: &FieldDef) -> String {
        format!("{} {}", self.receiver(def), self.namer.function(field))
    }

    fn scalar_of_struct(&mut self, def: &StructDef, field: &FieldDef) {
        let accessor = self.accessor(def, field);
        let name = self.type_name(field);
        let value = format!(
            "{}(rcv._tab.Pos + flatbuffers.UOffsetT({}))",
            self.getter(&field.ty),
            field.offset
        );
        let value = self.cast_to_enum(&field.ty, &value);
        self.code
            .push_str(&format!("{accessor}() {name} {{\n\treturn {value}\n}}\n"));
    }

    fn scalar_of_table(&mut self, def: &StructDef, field: &FieldDef) {
        let accessor = self.accessor(def, field);
        let name = self.type_name(field);
        let prefix = offset_prefix(field);
        let value = format!("{}(o + rcv._tab.Pos)", self.getter(&field.ty));
        let value = self.cast_to_enum(&field.ty, &value);
        let result = if field.is_scalar_optional() {
            format!("\t\tv := {value}\n\t\treturn &v")
        } else {
            format!("\t\treturn {value}")
        };
        let default = self.constant(field);
        self.code.push_str(&format!(
            "{accessor}() {name} {prefix}{result}\n\t}}\n\treturn {default}\n}}\n\n"
        ));
    }

    fn struct_of_struct(&mut self, def: &StructDef, field: &FieldDef) {
        let accessor = self.accessor(def, field);
        let name = self.type_name(field);
        self.code.push_str(&format!(
            "{accessor}(obj *{name}) *{name} {{\n\
             \tif obj == nil {{\n\
             \t\tobj = new({name})\n\
             \t}}\n\
             \tobj.Init(rcv._tab.Bytes, rcv._tab.Pos+{})\n\
             \treturn obj\n\
             }}\n",
            field.offset
        ));
    }

    fn struct_of_table(&mut self, def: &StructDef, field: &FieldDef) {
        let accessor = self.accessor(def, field);
        let name = self.type_name(field);
        let prefix = offset_prefix(field);
        let position = if self.idl.is_struct(&field.ty) {
            "o + rcv._tab.Pos"
        } else {
            "rcv._tab.Indirect(o + rcv._tab.Pos)"
        };
        self.code.push_str(&format!(
            "{accessor}(obj *{name}) *{name} {prefix}\
             \t\tx := {position}\n\
             \t\tif obj == nil {{\n\
             \t\t\tobj = new({name})\n\
             \t\t}}\n\
             \t\tobj.Init(rcv._tab.Bytes, x)\n\
             \t\treturn obj\n\t}}\n\treturn nil\n\
             }}\n\n"
        ));
    }

    fn string_field(&mut self, def: &StructDef, field: &FieldDef) {
        let accessor = self.accessor(def, field);
        let name = self.type_name(field);
        let prefix = offset_prefix(field);
        let getter = self.getter(&field.ty);
        self.code.push_str(&format!(
            "{accessor}() {name} {prefix}\
             \t\treturn {getter}(o + rcv._tab.Pos)\n\t}}\n\treturn nil\n\
             }}\n\n"
        ));
    }

    fn union_field(&mut self, def: &StructDef, field: &FieldDef) {
        let accessor = self.accessor(def, field);
        let name = self.type_pointer(&field.ty);
        let prefix = offset_prefix(field);
        let getter = self.getter(&field.ty);
        self.code.push_str(&format!(
            "{accessor}(obj {name}) bool {prefix}\
             \t\t{getter}(obj, o)\n\t\treturn true\n\t}}\n\
             \treturn false\n\
             }}\n\n"
        ));
    }

    fn element_struct(&mut self, def: &StructDef, field: &FieldDef, element: &StructDef) {
        let accessor = self.accessor(def, field);
        let name = self.type_name(field);
        let prefix = offset_prefix(field);
        let size = self.idl.inline_size(&field.ty.vector_type());
        let indirect = if element.fixed {
            ""
        } else {
            "\t\tx = rcv._tab.Indirect(x)\n"
        };
        self.code.push_str(&format!(
            "{accessor}(obj *{name}, j int) bool {prefix}\
             \t\tx := rcv._tab.Vector(o)\n\
             \t\tx += flatbuffers.UOffsetT(j) * {size}\n\
             {indirect}\
             \t\tobj.Init(rcv._tab.Bytes, x)\n\
             \t\treturn true\n\t}}\n\
             \treturn false\n\
             }}\n\n"
        ));
    }

    fn element_by_key(&mut self, def: &StructDef, field: &FieldDef, element: &StructDef) {
        let Some(key) = element.fields.iter().find(|field| field.key) else {
            return;
        };
        let receiver = self.receiver(def);
        let method = self.namer.field(field);
        let name = self.type_name(field);
        let key_type = self.native_type(&key.ty);
        let prefix = offset_prefix(field);
        self.code.push_str(&format!(
            "{receiver} {method}ByKey(obj *{name}, key {key_type}) bool {prefix}\
             \t\tx := rcv._tab.Vector(o)\n\
             \t\treturn obj.LookupByKey(key, x, rcv._tab.Bytes)\n\
             \t}}\n\
             \treturn false\n\
             }}\n\n"
        ));
    }

    fn element_value(&mut self, def: &StructDef, field: &FieldDef) {
        let element = field.ty.vector_type();
        let accessor = self.accessor(def, field);
        let name = self.type_name(field);
        let prefix = offset_prefix(field);
        let value = format!(
            "{}(a + flatbuffers.UOffsetT(j*{}))",
            self.getter(&field.ty),
            self.idl.inline_size(&element)
        );
        let value = self.cast_to_enum(&field.ty, &value);
        let default = match element.base_type {
            BaseType::String => "nil",
            BaseType::Bool => "false",
            _ => "0",
        };
        self.code.push_str(&format!(
            "{accessor}(j int) {name} {prefix}\
             \t\ta := rcv._tab.Vector(o)\n\
             \t\treturn {value}\n\t}}\n\
             \treturn {default}\n\
             }}\n\n"
        ));
    }

    /// The setter of a scalar, or of the scalars in a vector.
    pub(super) fn gen_struct_mutator(&mut self, def: &StructDef, field: &FieldDef) {
        gen_comment(&field.def.doc_comment, &mut self.code, &COMMENT, "");
        let ty = &field.ty;
        let receiver = self.receiver(def);
        let function = self.namer.function(field);
        if ty.base_type.is_scalar() {
            let setter = self.namer.method(ty.base_type.go_type());
            let name = self.type_get(ty);
            let value = self.cast_to_base_type(ty, "n");
            let offset = field.offset;
            let call = if def.fixed {
                format!("{setter}(rcv._tab.Pos+flatbuffers.UOffsetT({offset}), {value})")
            } else {
                format!("{setter}Slot({offset}, {value})")
            };
            self.code.push_str(&format!(
                "{receiver} Mutate{function}(n {name}) bool {{\n\
                 \treturn rcv._tab.Mutate{call}\n\
                 }}\n\n"
            ));
        } else if ty.is_vector() && ty.element.is_scalar() {
            let element = ty.vector_type();
            let setter = self.namer.method(element.base_type.go_type());
            let name = self.type_name(field);
            let prefix = offset_prefix(field);
            let size = self.idl.inline_size(&element);
            let value = self.cast_to_base_type(&element, "n");
            self.code.push_str(&format!(
                "{receiver} Mutate{function}(j int, n {name}) bool {prefix}\
                 \t\ta := rcv._tab.Vector(o)\n\
                 \t\treturn rcv._tab.Mutate{setter}(a+flatbuffers.UOffsetT(j*{size}), {value})\n\
                 \t}}\n\
                 \treturn false\n\
                 }}\n\n"
            ));
        }
    }

    /// The order of a sorted vector of tables.
    pub(super) fn gen_key_compare(&mut self, def: &StructDef, field: &FieldDef) {
        let name = self.namer.type_(def);
        let function = self.namer.function(field);
        let key = |object: &str| {
            if field.ty.is_string() {
                format!("string({object}.{function}())")
            } else {
                format!("{object}.{function}()")
            }
        };
        self.code.push_str(&format!(
            "func {name}KeyCompare(o1, o2 flatbuffers.UOffsetT, buf []byte) bool {{\n\
             \tobj1 := &{name}{{}}\n\
             \tobj2 := &{name}{{}}\n\
             \tobj1.Init(buf, flatbuffers.UOffsetT(len(buf))-o1)\n\
             \tobj2.Init(buf, flatbuffers.UOffsetT(len(buf))-o2)\n\
             \treturn {} < {}\n\
             }}\n\n",
            key("obj1"),
            key("obj2")
        ));
    }

    /// The binary search in a sorted vector of tables.
    pub(super) fn gen_lookup_by_key(&mut self, def: &StructDef, field: &FieldDef) {
        let name = self.namer.type_(def);
        let function = self.namer.function(field);
        let key_type = self.native_type(&field.ty);
        let (key, compare) = if field.ty.is_string() {
            self.imports.bytes = true;
            (
                "\tbKey := []byte(key)\n",
                format!("\t\tcomp := bytes.Compare(obj.{function}(), bKey)\n"),
            )
        } else {
            (
                "",
                format!(
                    "\t\tval := obj.{function}()\n\
                     \t\tcomp := 0\n\
                     \t\tif val > key {{\n\
                     \t\t\tcomp = 1\n\
                     \t\t}} else if val < key {{\n\
                     \t\t\tcomp = -1\n\
                     \t\t}}\n"
                ),
            )
        };
        self.code.push_str(&format!(
            "func (rcv *{name}) LookupByKey(key {key_type}, vectorLocation flatbuffers.UOffsetT, buf []byte) bool {{\n\
             \tspan := flatbuffers.GetUOffsetT(buf[vectorLocation-4:])\n\
             \tstart := flatbuffers.UOffsetT(0)\n\
             {key}\
             \tfor span != 0 {{\n\
             \t\tmiddle := span / 2\n\
             \t\ttableOffset := flatbuffers.GetIndirectOffset(buf, vectorLocation+4*(start+middle))\n\
             \t\tobj := &{name}{{}}\n\
             \t\tobj.Init(buf, tableOffset)\n\
             {compare}\
             \t\tif comp > 0 {{\n\
             \t\t\tspan = middle\n\
             \t\t}} else if comp < 0 {{\n\
             \t\t\tmiddle += 1\n\
             \t\t\tstart += middle\n\
             \t\t\tspan -= middle\n\
             \t\t}} else {{\n\
             \t\t\trcv.Init(buf, tableOffset)\n\
             \t\t\treturn true\n\
             \t\t}}\n\
             \t}}\n\
             \treturn false\n\
             }}\n\n"
        ));
    }
}
