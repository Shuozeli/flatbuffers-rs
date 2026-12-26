//! The object API: a class per table that owns its values.

use super::super::model::{BaseType, EnumDef, FieldDef, StructDef};
use super::{string_literal, swift_constant, Generator, MUTABLE};
use crate::codegen::CodeGenError;

/// The lines of the two constructors of a class.
#[derive(Default)]
struct Constructors {
    /// Copies the values from a buffer.
    buffer: Vec<String>,
    /// Sets the defaults.
    base: Vec<String>,
}

impl Generator<'_> {
    /// `unpack` and the start of `pack`. Leaves the block of `pack` open.
    pub(super) fn gen_object_extension_header(&mut self, type_name: &str) {
        self.code.set("OBJECTNAME", type_name);
        self.code.add("");
        self.code
            .add("{{ACCESS_TYPE}} func unpack() -> {{OBJECTNAME}} {");
        self.indent();
        self.code.add("return {{OBJECTNAME}}(self)");
        self.outdent();
        self.code.add("}");
        self.code.add(
            "{{ACCESS_TYPE}} static func pack(_ builder: inout FlatBufferBuilder, obj: inout \
             {{OBJECTNAME}}?) -> Offset {",
        );
        self.indent();
        self.code
            .add("guard var obj = obj else { return Offset() }");
        self.code.add("return pack(&builder, obj: &obj)");
        self.outdent();
        self.code.add("}");
        self.code.add("");
        self.code.add(
            "{{ACCESS_TYPE}} static func pack(_ builder: inout FlatBufferBuilder, obj: inout \
             {{OBJECTNAME}}) -> Offset {",
        );
        self.indent();
    }

    /// The constructor of a struct that copies it from a buffer.
    pub(super) fn gen_struct_object_constructor(&mut self, def: &StructDef) {
        self.code
            .add("{{ACCESS_TYPE}} init(_ _t: borrowing {{STRUCTNAME}}_Mutable) {");
        self.indent();
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            self.code.set("FIELDVAR", self.namer.variable(field));
            if field.ty.is_array() {
                let element = field.ty.vector_type();
                let raw_value = if self.idl.is_struct(&element) {
                    ".unpack()"
                } else if element.is_enum() {
                    ".rawValue"
                } else {
                    ""
                };
                self.code.set("RAW_VALUE", raw_value);
                self.code.add("let _v{{FIELDVAR}} = _t.{{FIELDVAR}}");
                self.code
                    .add("_{{FIELDVAR}} = InlineArray { _v{{FIELDVAR}}[$0]{{RAW_VALUE}} }");
            } else if self.idl.is_struct(&field.ty) {
                self.code.add("let _v{{FIELDVAR}} = _t.{{FIELDVAR}}");
                self.code.add("_{{FIELDVAR}} = _v{{FIELDVAR}}.unpack()");
            } else if field.ty.is_enum() {
                self.code.add("_{{FIELDVAR}} = _t.{{FIELDVAR}}.value");
            } else {
                self.code.add("_{{FIELDVAR}} = _t.{{FIELDVAR}}");
            }
        }
        self.outdent();
        self.code.add("}\n");
    }

    /// The class of a table.
    pub(super) fn gen_object_api(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        self.gen_os_version_checks();
        self.code.add(format!(
            "{{{{ACCESS_TYPE}}}} class {}: NativeObject {{\n",
            self.namer.namespaced_object_type(&def.def)
        ));
        self.indent();
        let mut constructors = Constructors::default();
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            self.gen_object_property(field, &mut constructors)?;
        }
        self.code.add("");
        let header = format!("_ _t: borrowing {}", self.namer.namespaced_type(&def.def));
        self.build_object_constructor(&constructors.buffer, &header);
        self.build_object_constructor(&constructors.base, "");
        self.code.add(
            "{{ACCESS_TYPE}} func serialize() -> ByteBuffer { return serialize(type: \
             {{STRUCTNAME}}.self) }\n",
        );
        self.outdent();
        self.code.add("}");
        Ok(())
    }

    /// Upstream `BuildObjectAPIConstructorBody`.
    fn gen_object_property(
        &mut self,
        field: &FieldDef,
        out: &mut Constructors,
    ) -> Result<(), CodeGenError> {
        let name = self.namer.field(field);
        let ty = self.gen_type(&field.ty)?;
        self.code.set("FIELDVAR", name.as_str());
        self.code.set("VALUETYPE", ty);
        match field.ty.base_type {
            BaseType::Struct => {
                let object_type = self.gen_object_type(&field.ty)?;
                self.code.set("VALUETYPE", object_type.as_str());
                let mark = if field.is_required() { "" } else { "?" };
                self.code.add(format!(
                    "{{{{ACCESS_TYPE}}}} var {{{{FIELDVAR}}}}: {{{{VALUETYPE}}}}{mark}"
                ));
                out.base.push(format!("{name} = {object_type}()"));
                out.buffer.push(if self.idl.is_struct(&field.ty) {
                    format!("{name} = _t.{name}")
                } else if field.is_required() {
                    format!("{name} = _t.{name}!.unpack()")
                } else {
                    format!("{name} = _t.{name}?.unpack()")
                });
            }
            BaseType::Array | BaseType::Vector => {
                self.gen_object_vector_property(field, &name, out)?;
            }
            BaseType::String => {
                let mark = if field.is_required() { "" } else { "?" };
                self.code.add(format!(
                    "{{{{ACCESS_TYPE}}}} var {{{{FIELDVAR}}}}: String{mark}"
                ));
                out.buffer.push(format!("{name} = _t.{name}"));
                if field.is_required() {
                    out.base.push(format!("{name} = \"\""));
                } else if field.is_default() {
                    out.base
                        .push(format!("{name} = {}", string_literal(&field.constant)));
                }
            }
            // Part of the union value.
            BaseType::UType => {}
            BaseType::Union => {
                self.gen_object_union_property(field, &name, false, &mut out.buffer)?;
            }
            _ => {
                out.buffer.push(format!("{name} = _t.{name}"));
                if field.ty.is_enum() {
                    // As upstream, the type of an optional enum lacks the `?`
                    // that the code needs, see `checks::option_warnings`.
                    self.code
                        .add("{{ACCESS_TYPE}} var {{FIELDVAR}}: {{VALUETYPE}}");
                    let default = self.enum_default_value(field)?;
                    out.base.push(format!("{name} = {default}"));
                } else {
                    let mark = if field.is_optional() { "?" } else { "" };
                    self.code.add(format!(
                        "{{{{ACCESS_TYPE}}}} var {{{{FIELDVAR}}}}: {{{{VALUETYPE}}}}{mark}"
                    ));
                    if !field.is_optional() {
                        out.base.push(format!("{name} = {}", swift_constant(field)));
                    }
                }
            }
        }
        Ok(())
    }

    /// Upstream `BuildObjectAPIConstructorBodyVectors`.
    fn gen_object_vector_property(
        &mut self,
        field: &FieldDef,
        name: &str,
        out: &mut Constructors,
    ) -> Result<(), CodeGenError> {
        let element = field.ty.vector_type();
        if element.base_type == BaseType::UType {
            return Ok(());
        }
        out.buffer.push(format!("{name} = []"));
        out.base.push(format!("{name} = []"));
        if element.base_type == BaseType::Union {
            return self.gen_object_union_property(field, name, true, &mut out.buffer);
        }
        let is_table = self.idl.is_table(&element);
        let object_type = self.gen_object_type(&element)?;
        self.code.set("VALUETYPE", object_type);
        let mark = if is_table || element.is_string() {
            "?"
        } else {
            ""
        };
        self.code.add(format!(
            "{{{{ACCESS_TYPE}}}} var {{{{FIELDVAR}}}}: [{{{{VALUETYPE}}}}{mark}]"
        ));
        if is_table {
            out.buffer.push(format!("for val in _t.{name}{{"));
            out.buffer.push(format!("    {name}.append(val.unpack())"));
            out.buffer.push("}".to_string());
        } else {
            out.buffer
                .push(format!("{name}.append(contentsOf: _t.{name})"));
        }
        Ok(())
    }

    /// Upstream `BuildUnionEnumSwitchCase`.
    fn gen_object_union_property(
        &mut self,
        field: &FieldDef,
        name: &str,
        is_vector: bool,
        buffer: &mut Vec<String>,
    ) -> Result<(), CodeGenError> {
        let idl = self.idl;
        let def: &EnumDef = idl.type_enum(&field.ty).ok_or_else(|| {
            CodeGenError::Internal(format!("field '{}' has no union", field.name()))
        })?;
        let union_type = self.namer.namespaced_type(&def.def);
        self.code.set("VALUETYPE", union_type.as_str());
        self.code.add(if is_vector {
            "{{ACCESS_TYPE}} var {{FIELDVAR}}: [{{VALUETYPE}}Union?]"
        } else {
            "{{ACCESS_TYPE}} var {{FIELDVAR}}: {{VALUETYPE}}Union?"
        });

        let (pad, index, argument) = if is_vector {
            ("    ", "[index]", "at: Int32(index), ")
        } else {
            ("", "", "")
        };
        if is_vector {
            buffer.push(format!("let _{name}Type = _t.{name}Type"));
            buffer.push(format!(
                "for index in _{name}Type.startIndex..<_{name}Type.endIndex {{"
            ));
        }
        buffer.push(format!("{pad}switch _t.{name}Type{index} {{"));
        for val in &def.vals {
            if val.union_type.base_type == BaseType::None {
                continue;
            }
            let variant = self.variant(val);
            let mutable = if idl.is_struct(&val.union_type) {
                MUTABLE
            } else {
                ""
            };
            let ty = self.gen_type(&val.union_type)? + mutable;
            buffer.push(format!("{pad}case .{variant}:"));
            buffer.push(format!(
                "{pad}  let _v = _t.{name}({argument}type: {ty}.self)"
            ));
            let value = format!("{union_type}Union(_v?.unpack(), type: .{variant})");
            buffer.push(if is_vector {
                format!("{pad}  {name}.append({value})")
            } else {
                format!("{pad}  {name} = {value}")
            });
        }
        buffer.push(format!("{pad}default: break"));
        buffer.push(format!("{pad}}}"));
        if is_vector {
            buffer.push("}".to_string());
        }
        Ok(())
    }

    // -- Packing -----------------------------------------------------------

    /// `unpack` and `pack` of a table.
    pub(super) fn gen_object_table_extension(
        &mut self,
        def: &StructDef,
    ) -> Result<(), CodeGenError> {
        let object_name = self.namer.namespaced_object_type(&def.def);
        self.gen_object_extension_header(&object_name);
        // Offsets are created before the table is started.
        let mut body = Vec::new();
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            let name = self.namer.field(field);
            let function = if field.ty.is_series() {
                "addVectorOf("
            } else {
                "add("
            };
            let add = format!("{{{{STRUCTNAME}}}}.{function}{name}: ");
            match field.ty.base_type {
                BaseType::Array | BaseType::Vector => {
                    self.gen_pack_vector(field, &name)?;
                    body.push(format!("{add}__{name}, &builder)"));
                }
                BaseType::Union => {
                    self.code.add(format!(
                        "let __{name} = obj.{name}?.pack(builder: &builder) ?? Offset()"
                    ));
                    body.push(format!("if let o = obj.{name}?.type {{"));
                    body.push(format!("  {{{{STRUCTNAME}}}}.add({name}Type: o, &builder)"));
                    body.push(format!("  {add}__{name}, &builder)"));
                    body.push("}\n".to_string());
                }
                BaseType::Struct if self.idl.is_table(&field.ty) => {
                    let ty = self.gen_type(&field.ty)?;
                    self.code.add(format!(
                        "let __{name} = {ty}.pack(&builder, obj: &obj.{name})"
                    ));
                    body.push(format!("{add}__{name}, &builder)"));
                }
                BaseType::String => {
                    if field.is_required() {
                        self.code
                            .add(format!("let __{name} = builder.create(string: obj.{name})"));
                    } else {
                        self.gen_pack_optional_string(&name);
                    }
                    body.push(format!("{add}__{name}, &builder)"));
                }
                BaseType::UType => {}
                _ => body.push(format!("{add}obj.{name}, &builder)")),
            }
        }
        self.code
            .add("let __root = {{STRUCTNAME}}.start{{SHORT_STRUCTNAME}}(&builder)");
        for line in &body {
            self.code.add(line);
        }
        self.code
            .add("return {{STRUCTNAME}}.end{{SHORT_STRUCTNAME}}(&builder, start: __root)");
        self.outdent();
        self.code.add("}");
        Ok(())
    }

    /// Upstream `BuildingOptionalObjects`.
    fn gen_pack_optional_string(&mut self, name: &str) {
        self.code.add(format!("let __{name}: Offset"));
        self.code.add(format!("if let s = obj.{name} {{"));
        self.indent();
        self.code
            .add(format!("__{name} = builder.create(string: s)"));
        self.outdent();
        self.code.add("} else {");
        self.indent();
        self.code.add(format!("__{name} = Offset()"));
        self.outdent();
        self.code.add("}");
        self.code.add("");
    }

    /// Upstream `GenerateVectorObjectAPITableExtension`.
    fn gen_pack_vector(&mut self, field: &FieldDef, name: &str) -> Result<(), CodeGenError> {
        let element = field.ty.vector_type();
        match element.base_type {
            BaseType::Union => {
                self.code.add(format!("var __{name}__: [Offset] = []"));
                self.code.add(format!("for i in obj.{name} {{"));
                self.indent();
                self.code
                    .add("guard let off = i?.pack(builder: &builder) else { continue }");
                self.code.add(format!("__{name}__.append(off)"));
                self.outdent();
                self.code.add("}");
                self.code.add(format!(
                    "let __{name} = builder.createVector(ofOffsets: __{name}__)"
                ));
                self.code.add(format!(
                    "let __{name}Type = builder.createVector(obj.{name}.compactMap {{ $0?.type }})"
                ));
            }
            BaseType::UType => {}
            BaseType::Struct if self.idl.is_table(&element) => {
                let ty = self.gen_type(&element)?;
                self.code.add(format!("var __{name}__: [Offset] = []"));
                self.code.add(format!("for var i in obj.{name} {{"));
                self.indent();
                self.code
                    .add(format!("__{name}__.append({ty}.pack(&builder, obj: &i))"));
                self.outdent();
                self.code.add("}");
                self.code.add(format!(
                    "let __{name} = builder.createVector(ofOffsets: __{name}__)"
                ));
            }
            BaseType::Struct => {
                let start = self.namer.method2("start_vector_of", name);
                self.code.add(format!(
                    "{{{{STRUCTNAME}}}}.{start}(obj.{name}.count, in: &builder)"
                ));
                // The buffer is written from its end; upstream forgets that and
                // reverses the vector.
                self.code
                    .add(format!("for val in obj.{name}.reversed() {{"));
                self.indent();
                self.code.add("builder.create(struct: val)");
                self.outdent();
                self.code.add("}");
                self.code.add(format!(
                    "let __{name} = builder.endVector(len: obj.{name}.count)"
                ));
            }
            BaseType::String => self.code.add(format!(
                "let __{name} = builder.createVector(ofStrings: obj.{name}.compactMap({{ $0 }}) )"
            )),
            _ => self
                .code
                .add(format!("let __{name} = builder.createVector(obj.{name})")),
        }
        Ok(())
    }
}
