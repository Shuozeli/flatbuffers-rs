//! The object API: Go structs that hold a whole table (`--gen-object-api`).

use super::super::base::unsupported;
use super::super::model::{BaseType, EnumDef, FieldDef, StructDef};
use super::Generator;
use crate::codegen::CodeGenError;

impl Generator<'_> {
    pub(super) fn gen_native_union(&mut self, def: &EnumDef) -> Result<(), CodeGenError> {
        let native = self.namer.object_type(def);
        let name = self.namer.type_(def);
        self.code.push_str(&format!(
            "type {native} struct {{\n\
             \tType {name}\n\
             \tValue interface{{}}\n\
             }}\n\n\
             func (t *{native}) Pack(builder *flatbuffers.Builder) flatbuffers.UOffsetT {{\n\
             \tif t == nil {{\n\t\treturn 0\n\t}}\n\
             \tswitch t.Type {{\n"
        ));
        for val in def.vals.iter().filter(|val| val.is_non_zero()) {
            let member = self.native_type(&val.union_type);
            self.code.push_str(&format!(
                "\tcase {}:\n\t\treturn t.Value.({member}).Pack(builder)\n",
                self.namer.enum_variant(def, val)
            ));
        }
        self.code.push_str(&format!(
            "\t}}\n\treturn 0\n}}\n\n\
             func (rcv {name}) UnPack(table flatbuffers.Table) *{native} {{\n\
             \tswitch rcv {{\n"
        ));
        for val in def.vals.iter().filter(|val| val.is_non_zero()) {
            // Upstream crashes for strings.
            let member = self.target(&def.def, &val.union_type)?;
            let member = self.wrap_and_track(&member.def, member.name());
            let variant = self.namer.enum_variant(def, val);
            let result = self.wrap_and_track(&def.def, &native);
            self.code.push_str(&format!(
                "\tcase {variant}:\n\
                 \t\tvar x {member}\n\
                 \t\tx.Init(table.Bytes, table.Pos)\n\
                 \t\treturn &{result}{{Type: {variant}, Value: x.UnPack()}}\n"
            ));
        }
        self.code.push_str("\t}\n\treturn nil\n}\n\n");
        Ok(())
    }

    pub(super) fn gen_native_struct(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        self.code
            .push_str(&format!("type {} struct {{\n", self.namer.object_type(def)));
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            if field.is_scalar() && self.idl.is_union(&field.ty) {
                continue;
            }
            let pointer = if field.is_scalar_optional() { "*" } else { "" };
            let native = self.native_type(&field.ty);
            self.code.push_str(&format!(
                "\t{} {pointer}{native} `json:\"{}\"`\n",
                self.namer.field(field),
                field.name()
            ));
        }
        self.code.push_str("}\n\n");
        if def.fixed {
            self.gen_struct_pack(def)?;
            self.gen_struct_unpack_to(def);
        } else {
            self.gen_table_pack(def)?;
            self.gen_table_unpack_to(def)?;
        }
        let name = self.namer.type_(def);
        let native = self.namer.object_type(def);
        self.code.push_str(&format!(
            "func (rcv *{name}) UnPack() *{native} {{\n\
             \tif rcv == nil {{\n\t\treturn nil\n\t}}\n\
             \tt := &{native}{{}}\n\
             \trcv.UnPackTo(t)\n\
             \treturn t\n\
             }}\n\n"
        ));
        Ok(())
    }

    fn begin_pack(&mut self, def: &StructDef) {
        self.code.push_str(&format!(
            "func (t *{}) Pack(builder *flatbuffers.Builder) flatbuffers.UOffsetT {{\n\
             \tif t == nil {{\n\t\treturn 0\n\t}}\n",
            self.namer.object_type(def)
        ));
    }

    fn begin_unpack_to(&mut self, def: &StructDef) {
        self.code.push_str(&format!(
            "func (rcv *{}) UnPackTo(t *{}) {{\n",
            self.namer.type_(def),
            self.namer.object_type(def)
        ));
    }

    fn gen_table_pack(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        self.begin_pack(def);
        let fields = || def.fields.iter().filter(|field| !field.deprecated);
        for field in fields().filter(|field| !field.is_scalar()) {
            self.gen_offset(def, field)?;
        }
        let table = self.namer.type_(def);
        self.code.push_str(&format!("\t{table}Start(builder)\n"));
        for field in fields() {
            self.gen_add_native_field(&table, field);
        }
        self.code
            .push_str(&format!("\treturn {table}End(builder)\n}}\n\n"));
        Ok(())
    }

    /// Write what a field refers to, before its table is started.
    fn gen_offset(&mut self, def: &StructDef, field: &FieldDef) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let name = self.namer.field(field);
        let variable = self.namer.variable(field);
        let text = match ty.base_type {
            BaseType::String if field.is_required() => {
                format!("\t{variable}Offset := builder.CreateString(t.{name})\n")
            }
            BaseType::String => format!(
                "\t{variable}Offset := flatbuffers.UOffsetT(0)\n\
                 \tif t.{name} != \"\" {{\n\
                 \t\t{variable}Offset = builder.CreateString(t.{name})\n\
                 \t}}\n"
            ),
            BaseType::Vector if ty.element == BaseType::UChar && ty.enum_def.is_none() => format!(
                "\t{variable}Offset := flatbuffers.UOffsetT(0)\n\
                 \tif t.{name} != nil {{\n\
                 \t\t{variable}Offset = builder.CreateByteString(t.{name})\n\
                 \t}}\n"
            ),
            BaseType::Vector => self.vector_offset(def, field),
            // Written inside the table.
            BaseType::Struct if self.idl.is_struct(ty) => String::new(),
            BaseType::Struct => format!("\t{variable}Offset := t.{name}.Pack(builder)\n"),
            BaseType::Union => format!("\t{variable}Offset := t.{name}.Pack(builder)\n\n"),
            _ => return Err(unsupported(&field.def, "the field type is not supported")),
        };
        self.code.push_str(&text);
        Ok(())
    }

    fn vector_offset(&self, def: &StructDef, field: &FieldDef) -> String {
        let name = self.namer.field(field);
        let variable = self.namer.variable(field);
        let element = field.ty.vector_type();
        let is_struct = self.idl.is_struct(&element);
        let mut code = format!(
            "\t{variable}Offset := flatbuffers.UOffsetT(0)\n\
             \tif t.{name} != nil {{\n\
             \t\t{variable}Length := len(t.{name})\n"
        );
        let element_offset = match element.base_type {
            BaseType::String => Some(format!("builder.CreateString(t.{name}[j])")),
            BaseType::Struct if !is_struct => Some(format!("t.{name}[j].Pack(builder)")),
            _ => None,
        };
        if let Some(offset) = element_offset {
            code.push_str(&format!(
                "\t\t{variable}Offsets := make([]flatbuffers.UOffsetT, {variable}Length)\n\
                 \t\tfor j := 0; j < {variable}Length; j++ {{\n\
                 \t\t\t{variable}Offsets[j] = {offset}\n\
                 \t\t}}\n"
            ));
        }
        let write = if element.base_type.is_scalar() {
            format!(
                "builder.Prepend{}({})",
                self.method(&element),
                self.cast_to_base_type(&element, &format!("t.{name}[j]"))
            )
        } else if is_struct {
            format!("t.{name}[j].Pack(builder)")
        } else {
            format!("builder.PrependUOffsetT({variable}Offsets[j])")
        };
        code.push_str(&format!(
            "\t\t{}Start{}Vector(builder, {variable}Length)\n\
             \t\tfor j := {variable}Length - 1; j >= 0; j-- {{\n\
             \t\t\t{write}\n\
             \t\t}}\n\
             \t\t{variable}Offset = builder.EndVector({variable}Length)\n\
             \t}}\n",
            self.namer.type_(def),
            self.namer.function(field)
        ));
        code
    }

    /// Add a field to its table.
    fn gen_add_native_field(&mut self, table: &str, field: &FieldDef) {
        let name = self.namer.field(field);
        let function = self.namer.function(field);
        let is_union = self.idl.is_union(&field.ty);
        if field.is_scalar() {
            // The discriminator is added with its union.
            let add = |value: &str| {
                if is_union {
                    String::new()
                } else {
                    format!("\t{table}Add{function}(builder, {value})\n")
                }
            };
            if field.is_scalar_optional() {
                let add = add(&format!("*t.{name}"));
                self.code
                    .push_str(&format!("\tif t.{name} != nil {{\n\t{add}\t}}\n"));
            } else {
                self.code.push_str(&add(&format!("t.{name}")));
            }
            return;
        }
        let variable = self.namer.variable(field);
        if self.idl.is_struct(&field.ty) {
            self.code
                .push_str(&format!("\t{variable}Offset := t.{name}.Pack(builder)\n"));
        } else if is_union {
            self.code.push_str(&format!(
                "\tif t.{name} != nil {{\n\
                 \t\t{table}Add{}(builder, t.{name}.Type)\n\
                 \t}}\n",
                self.type_method(field)
            ));
        }
        self.code.push_str(&format!(
            "\t{table}Add{function}(builder, {variable}Offset)\n"
        ));
    }

    /// The accessor of the discriminator of a union.
    fn type_method(&self, field: &FieldDef) -> String {
        self.namer.method(&format!("{}_type", field.name()))
    }

    fn gen_table_unpack_to(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        self.begin_unpack_to(def);
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            let ty = &field.ty;
            let name = self.namer.field(field);
            let variable = self.namer.variable(field);
            let text = match ty.base_type {
                base_type if base_type.is_scalar() && self.idl.is_union(ty) => String::new(),
                base_type if base_type.is_scalar() => format!("\tt.{name} = rcv.{name}()\n"),
                BaseType::String => format!("\tt.{name} = string(rcv.{name}())\n"),
                BaseType::Vector if ty.element == BaseType::UChar && ty.enum_def.is_none() => {
                    format!("\tt.{name} = rcv.{name}Bytes()\n")
                }
                BaseType::Vector => self.unpack_vector(field)?,
                BaseType::Struct => format!("\tt.{name} = rcv.{name}(nil).UnPack()\n"),
                BaseType::Union => format!(
                    "\t{variable}Table := flatbuffers.Table{{}}\n\
                     \tif rcv.{}(&{variable}Table) {{\n\
                     \t\tt.{name} = rcv.{}().UnPack({variable}Table)\n\
                     \t}}\n",
                    self.namer.method(field),
                    self.type_method(field)
                ),
                _ => return Err(unsupported(&field.def, "the field type is not supported")),
            };
            self.code.push_str(&text);
        }
        self.code.push_str("}\n\n");
        Ok(())
    }

    fn unpack_vector(&mut self, field: &FieldDef) -> Result<String, CodeGenError> {
        let ty = &field.ty;
        let name = self.namer.field(field);
        let variable = self.namer.variable(field);
        let native = self.native_type(ty);
        let (read, value) = match ty.element {
            element if element.is_scalar() => (String::new(), format!("rcv.{name}(j)")),
            BaseType::String => (String::new(), format!("string(rcv.{name}(j))")),
            BaseType::Struct => {
                let element = self.target(&field.def, ty)?;
                let element = self.wrap_and_track(&element.def, element.name());
                (
                    format!("\t\tx := {element}{{}}\n\t\trcv.{name}(&x, j)\n"),
                    "x.UnPack()".to_string(),
                )
            }
            _ => return Err(unsupported(&field.def, "vectors of unions")),
        };
        Ok(format!(
            "\t{variable}Length := rcv.{name}Length()\n\
             \tt.{name} = make({native}, {variable}Length)\n\
             \tfor j := 0; j < {variable}Length; j++ {{\n\
             {read}\
             \t\tt.{name}[j] = {value}\n\
             \t}}\n"
        ))
    }

    fn gen_struct_pack(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        self.begin_pack(def);
        let mut args = String::new();
        self.struct_pack_args(def, "", &mut args)?;
        self.code.push_str(&format!(
            "\treturn Create{}(builder{args})\n}}\n",
            self.namer.type_(def)
        ));
        Ok(())
    }

    fn struct_pack_args(
        &self,
        def: &StructDef,
        prefix: &str,
        out: &mut String,
    ) -> Result<(), CodeGenError> {
        for field in &def.fields {
            let name = format!("{prefix}{}", self.namer.field(field));
            if self.idl.is_struct(&field.ty) {
                let nested = self.target(&field.def, &field.ty)?;
                self.struct_pack_args(nested, &format!("{name}."), out)?;
            } else {
                out.push_str(&format!(", t.{name}"));
            }
        }
        Ok(())
    }

    fn gen_struct_unpack_to(&mut self, def: &StructDef) {
        self.begin_unpack_to(def);
        for field in &def.fields {
            let read = if self.idl.is_struct(&field.ty) {
                "(nil).UnPack()"
            } else {
                "()"
            };
            self.code.push_str(&format!(
                "\tt.{} = rcv.{}{read}\n",
                self.namer.field(field),
                self.namer.method(field)
            ));
        }
        self.code.push_str("}\n\n");
    }
}
