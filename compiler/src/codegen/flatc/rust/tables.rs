//! Tables: accessors, verifiers and builders.

use super::super::model::{EnumDef, FieldDef, StructDef};
use super::enums::UnionVariant;
use super::types::{is_optional_to_builder, DefaultContext, FullType};
use super::Generator;
use crate::codegen::CodeGenError;

/// The sizes in the order in which `create` adds fields.
const SIZES: [usize; 4] = [8, 4, 2, 1];

impl<'a> Generator<'a> {
    /// Run `gen` for every field that is not deprecated, indented by one level.
    fn for_table_fields(
        &mut self,
        fields: impl Iterator<Item = &'a FieldDef>,
        mut gen: impl FnMut(&mut Self, &'a FieldDef) -> Result<(), CodeGenError>,
    ) -> Result<(), CodeGenError> {
        for field in fields.filter(|field| !field.deprecated) {
            let offset_name = self.namer.legacy_rust_field_offset_name(field);
            self.code.set("OFFSET_NAME", offset_name);
            self.code.set("OFFSET_VALUE", field.offset.to_string());
            self.code.set("FIELD", self.namer.field(field));
            let default = self.default_value(field, DefaultContext::Builder)?;
            self.code.set("BLDR_DEF_VAL", default);
            let discriminant = self.namer.legacy_rust_union_type_method(field);
            self.code.set("DISCRIMINANT", discriminant);
            self.code.increment_indent();
            gen(self, field)?;
            self.code.decrement_indent();
        }
        Ok(())
    }

    /// The path to a member of a union other than `NONE`, and to its table.
    fn set_union_variant(&mut self, union: &EnumDef, (val, table): UnionVariant<'_>) {
        let variant = self.namer.enum_variant(union, val);
        let variant = self.wrap(&union.def.namespace, &variant);
        self.code.set("U_ELEMENT_ENUM_TYPE", variant);
        let table = self.wrap_def(&table.def);
        self.code.set("U_ELEMENT_TABLE_TYPE", table);
        self.code.set("U_ELEMENT_NAME", self.namer.function(val));
    }

    /// An accessor struct, a builder struct, and a function to create a table.
    pub(super) fn gen_table(&mut self, def: &'a StructDef) -> Result<(), CodeGenError> {
        let opts = self.idl.opts;
        self.code.add("");
        self.set_access_type(&def.def);
        self.code.set("STRUCT_TY", self.namer.type_(def));
        self.code.add("{{ACCESS_TYPE}} enum {{STRUCT_TY}}Offset {}");
        self.code.add("");
        self.gen_comment(&def.def.doc_comment, "");
        self.code.add_lines(
            r#"
#[derive(Copy, Clone, PartialEq)]
{{ACCESS_TYPE}} struct {{STRUCT_TY}}<'a> {
    pub _tab: ::flatbuffers::Table<'a>,
}

impl<'a> ::flatbuffers::Follow<'a> for {{STRUCT_TY}}<'a> {
    type Inner = {{STRUCT_TY}}<'a>;

    #[inline]
    unsafe fn follow(buf: &'a [u8], loc: usize) -> Self::Inner {
        Self { _tab: unsafe { ::flatbuffers::Table::new(buf, loc) } }
    }
}

impl<'a> {{STRUCT_TY}}<'a> {
"#,
        );
        self.for_table_fields(def.fields.iter(), |this, _| {
            this.code
                .add("pub const {{OFFSET_NAME}}: ::flatbuffers::VOffsetT = {{OFFSET_VALUE}};");
            Ok(())
        })?;
        if !def.fields.is_empty() {
            self.code.add("");
        }
        if opts.generate_name_strings {
            self.gen_fully_qualified_name_getter(&def.def);
        }
        self.gen_create(def)?;
        if opts.generate_object_based_api {
            self.gen_table_unpack(def)?;
        }
        self.for_table_fields(def.fields.iter(), Self::gen_accessor)?;
        self.for_table_fields(def.fields.iter(), Self::gen_union_accessors)?;
        self.code.add("}");
        self.code.add("");
        self.gen_verifier(def)?;
        self.gen_args(def)?;
        if opts.rust_serialize {
            self.gen_table_serialize(def)?;
        }
        self.gen_builder(def)?;
        self.gen_table_debug(def)
    }

    /// `create`, which uses the builder to create a table with one call.
    fn gen_create(&mut self, def: &'a StructDef) -> Result<(), CodeGenError> {
        let unused = if def.fields.is_empty() { "_" } else { "" };
        self.code.set("MAYBE_US", unused);
        let needs_lifetime = self.needs_lifetime(def)?;
        let lifetime = if needs_lifetime { "<'args>" } else { "" };
        self.code.set("MAYBE_LT", lifetime);
        self.code.add_lines(
            r#"
    #[inline]
    pub unsafe fn init_from_table(table: ::flatbuffers::Table<'a>) -> Self {
        {{STRUCT_TY}} { _tab: table }
    }

    #[allow(unused_mut)]
    pub fn create<'bldr: 'args, 'args: 'mut_bldr, 'mut_bldr, A: ::flatbuffers::Allocator + 'bldr>(
        _fbb: &'mut_bldr mut ::flatbuffers::FlatBufferBuilder<'bldr, A>,
        {{MAYBE_US}}args: &'args {{STRUCT_TY}}Args{{MAYBE_LT}}
    ) -> ::flatbuffers::WIPOffset<{{STRUCT_TY}}<'bldr>> {
        let mut builder = {{STRUCT_TY}}Builder::new(_fbb);
"#,
        );
        let sizes = if def.sortbysize { &SIZES[..] } else { &[1] };
        for size in sizes {
            let has_size =
                |field: &&FieldDef| !def.sortbysize || field.ty.base_type.size_of() == *size;
            let fields = def.fields.iter().rev().filter(has_size);
            self.for_table_fields(fields, |this, field| {
                this.code.add(if is_optional_to_builder(field) {
                    "    if let Some(x) = args.{{FIELD}} { builder.add_{{FIELD}}(x); }"
                } else {
                    "    builder.add_{{FIELD}}(args.{{FIELD}});"
                });
                Ok(())
            })?;
        }
        self.code.add_lines(
            r#"
        builder.finish()
    }

"#,
        );
        Ok(())
    }

    /// An accessor returns an `Option` if the field can be missing.
    fn gen_accessor(&mut self, field: &'a FieldDef) -> Result<(), CodeGenError> {
        self.code.add("");
        let return_type = self.accessor_return_type(field, "'a")?;
        self.code.set("RETURN_TYPE", return_type);
        self.code
            .set("FOLLOW_TYPE", self.follow_type(&field.ty, "'a")?);
        let default = if field.is_default() {
            let value = self.default_value(field, DefaultContext::Accessor)?;
            format!("Some({value})")
        } else {
            "None".to_string()
        };
        self.code.set("DEFAULT", default);
        let unwrap = if field.is_optional() { "" } else { ".unwrap()" };
        self.code.set("UNWRAP", unwrap);
        self.gen_comment(&field.def.doc_comment, "");
        self.code.add_lines(
            r#"
#[inline]
pub fn {{FIELD}}(&self) -> {{RETURN_TYPE}} {
    // Safety:
    // Created from valid Table for this object
    // which contains a valid value in this slot
    unsafe { self._tab.get::<{{FOLLOW_TYPE}}>({{STRUCT_TY}}::{{OFFSET_NAME}}, {{DEFAULT}}){{UNWRAP}}}
}
"#,
        );
        if field.key {
            self.gen_key_field_methods(field)?;
        }
        if let Some(nested) = field.nested_flatbuffer {
            let nested = self.wrap_def(&self.idl.struct_def(nested).def);
            self.gen_nested_flatbuffer(field, &nested);
        }
        Ok(())
    }

    fn gen_nested_flatbuffer(&mut self, field: &FieldDef, nested: &str) {
        self.code.set("NESTED", nested);
        self.code.add("");
        if field.is_required() {
            self.code.add_lines(
                r#"
pub fn {{FIELD}}_nested_flatbuffer(&'a self) -> {{NESTED}}<'a> {
    let data = self.{{FIELD}}();
    use ::flatbuffers::Follow;
    // Safety:
    // Created from a valid Table for this object
    // Which contains a valid flatbuffer in this slot
    unsafe { <::flatbuffers::ForwardsUOffset<{{NESTED}}<'a>>>::follow(data.bytes(), 0) }
}
"#,
            );
            return;
        }
        // A field that is empty by default has no buffer then. Upstream takes
        // its vector for an `Option`.
        self.code.set(
            "DATA",
            if field.is_default() {
                "Some(self.{{FIELD}}()).filter(|data| !data.is_empty())"
            } else {
                "self.{{FIELD}}()"
            }
            .replace("{{FIELD}}", &self.namer.field(field)),
        );
        self.code.add_lines(
            r#"
pub fn {{FIELD}}_nested_flatbuffer(&'a self) -> Option<{{NESTED}}<'a>> {
    {{DATA}}.map(|data| {
        use ::flatbuffers::Follow;
        // Safety:
        // Created from a valid Table for this object
        // Which contains a valid flatbuffer in this slot
        unsafe { <::flatbuffers::ForwardsUOffset<{{NESTED}}<'a>>>::follow(data.bytes(), 0) }
    })
}
"#,
        );
    }

    fn gen_union_accessors(&mut self, field: &'a FieldDef) -> Result<(), CodeGenError> {
        let FullType::UnionValue(union) = self.full_type(&field.ty)? else {
            return Ok(());
        };
        for variant in self.union_variants(union)? {
            self.set_union_variant(union, variant);
            // The name of the type field has no escaped keyword.
            self.code.add_lines(
                r#"

#[inline]
#[allow(non_snake_case)]
pub fn {{FIELD}}_as_{{U_ELEMENT_NAME}}(&self) -> Option<{{U_ELEMENT_TABLE_TYPE}}<'a>> {
    if self.{{DISCRIMINANT}}() == {{U_ELEMENT_ENUM_TYPE}} {
"#,
            );
            self.code.add_lines(if field.is_required() {
                r#"
        let u = self.{{FIELD}}();
        // Safety:
        // Created from a valid Table for this object
        // Which contains a valid union in this slot
    Some(unsafe { {{U_ELEMENT_TABLE_TYPE}}::init_from_table(u) })
"#
            } else {
                r#"
        self.{{FIELD}}().map(|t| {
            // Safety:
            // Created from a valid Table for this object
            // Which contains a valid union in this slot
            unsafe { {{U_ELEMENT_TABLE_TYPE}}::init_from_table(t) }
        })
"#
            });
            self.code.add_lines(
                r#"
    } else {
        None
    }
}
"#,
            );
        }
        Ok(())
    }

    fn gen_verifier(&mut self, def: &'a StructDef) -> Result<(), CodeGenError> {
        self.code.add_lines(
            r#"
impl ::flatbuffers::Verifiable for {{STRUCT_TY}}<'_> {
    #[inline]
    fn run_verifier(
        v: &mut ::flatbuffers::Verifier, pos: usize
    ) -> Result<(), ::flatbuffers::InvalidFlatbuffer> {
        v.visit_table(pos)?
"#,
        );
        self.for_table_fields(def.fields.iter(), |this, field| {
            let is_required = if field.is_required() { "true" } else { "false" };
            this.code.set("IS_REQ", is_required);
            let union = match this.full_type(&field.ty)? {
                FullType::UnionKey(_) => return Ok(()),
                FullType::UnionValue(union) => union,
                _ => {
                    this.code.set("TY", this.follow_type(&field.ty, "'_")?);
                    this.code.add(
                        "        .visit_field::<{{TY}}>(\"{{FIELD}}\", \
                         Self::{{OFFSET_NAME}}, {{IS_REQ}})?",
                    );
                    return Ok(());
                }
            };
            this.code.set("UNION_TYPE", this.wrap_def(&union.def));
            let offset_name = this.namer.legacy_rust_union_type_offset_name(field);
            this.code.set("UNION_TYPE_OFFSET_NAME", offset_name);
            this.code.add(
                "        .visit_union::<{{UNION_TYPE}}, _>(\"{{DISCRIMINANT}}\", \
                 Self::{{UNION_TYPE_OFFSET_NAME}}, \"{{FIELD}}\", Self::{{OFFSET_NAME}}, \
                 {{IS_REQ}}, |key, v, pos| {",
            );
            this.code.add("            match key {");
            for variant in this.union_variants(union)? {
                this.set_union_variant(union, variant);
                this.code.add(
                    "                {{U_ELEMENT_ENUM_TYPE}} => v.verify_union_variant::\
                     <::flatbuffers::ForwardsUOffset<{{U_ELEMENT_TABLE_TYPE}}>>(\
                     \"{{U_ELEMENT_ENUM_TYPE}}\", pos),",
                );
            }
            this.code.add("                _ => Ok(()),");
            this.code.add("            }");
            this.code.add("        })?");
            Ok(())
        })?;
        self.code.add_lines(
            r#"
            .finish();
        Ok(())
    }
}

"#,
        );
        Ok(())
    }

    /// The arguments of `create`, with their defaults.
    fn gen_args(&mut self, def: &'a StructDef) -> Result<(), CodeGenError> {
        let lifetime = if self.needs_lifetime(def)? {
            "<'a>"
        } else {
            ""
        };
        self.code.set("MAYBE_LT", lifetime);
        self.code
            .add("{{ACCESS_TYPE}} struct {{STRUCT_TY}}Args{{MAYBE_LT}} {");
        self.for_table_fields(def.fields.iter(), |this, field| {
            this.code.set("PARAM_TYPE", this.args_type(field)?);
            this.code.add("pub {{FIELD}}: {{PARAM_TYPE}},");
            Ok(())
        })?;
        self.code.add_lines(
            r#"
}

impl<'a> Default for {{STRUCT_TY}}Args{{MAYBE_LT}} {
    #[inline]
    fn default() -> Self {
        {{STRUCT_TY}}Args {
"#,
        );
        self.for_table_fields(def.fields.iter(), |this, field| {
            this.code.add(if field.is_required() {
                "        {{FIELD}}: {{BLDR_DEF_VAL}}, // required field"
            } else {
                "        {{FIELD}}: {{BLDR_DEF_VAL}},"
            });
            Ok(())
        })?;
        self.code.add_lines(
            r#"
        }
    }
}

"#,
        );
        Ok(())
    }

    fn gen_table_serialize(&mut self, def: &'a StructDef) -> Result<(), CodeGenError> {
        self.code.set("NUM_FIELDS", def.fields.len().to_string());
        self.code
            .set("MAYBE_MUT", if def.fields.is_empty() { "" } else { "mut " });
        self.code.add_lines(
            r#"
impl Serialize for {{STRUCT_TY}}<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let {{MAYBE_MUT}}s = serializer.serialize_struct("{{STRUCT_TY}}", {{NUM_FIELDS}})?;
"#,
        );
        self.for_table_fields(def.fields.iter(), |this, field| {
            if let FullType::UnionValue(union) = this.full_type(&field.ty)? {
                this.code.set("ENUM_TY", this.wrap_def(&union.def));
                this.code.add("    match self.{{DISCRIMINANT}}() {");
                this.code.add("        {{ENUM_TY}}::NONE => (),");
                for variant in this.union_variants(union)? {
                    this.set_object_variant(variant);
                    this.code.add_lines(
                        r#"
            {{ENUM_TY}}::{{VARIANT_NAME}} => {
                let f = self.{{FIELD}}_as_{{U_ELEMENT_NAME}}()
                    .expect("Invalid union table, expected `{{ENUM_TY}}::{{VARIANT_NAME}}`.");
                s.serialize_field("{{FIELD}}", &f)?;
            }
"#,
                    );
                }
                this.code.add("        _ => unimplemented!(),");
                this.code.add("    }");
            } else if field.is_optional() {
                this.code.add_lines(
                    r#"
    if let Some(f) = self.{{FIELD}}() {
        s.serialize_field("{{FIELD}}", &f)?;
    } else {
        s.skip_field("{{FIELD}}")?;
    }
"#,
                );
            } else {
                this.code
                    .add("    s.serialize_field(\"{{FIELD}}\", &self.{{FIELD}}())?;");
            }
            Ok(())
        })?;
        self.code.add_lines(
            r#"
        s.end()
    }
}

"#,
        );
        Ok(())
    }

    fn gen_builder(&mut self, def: &'a StructDef) -> Result<(), CodeGenError> {
        self.code.add_lines(
            r#"
{{ACCESS_TYPE}} struct {{STRUCT_TY}}Builder<'a: 'b, 'b, A: ::flatbuffers::Allocator + 'a> {
    fbb_: &'b mut ::flatbuffers::FlatBufferBuilder<'a, A>,
    start_: ::flatbuffers::WIPOffset<::flatbuffers::TableUnfinishedWIPOffset>,
}

impl<'a: 'b, 'b, A: ::flatbuffers::Allocator + 'a> {{STRUCT_TY}}Builder<'a, 'b, A> {
"#,
        );
        self.for_table_fields(def.fields.iter(), |this, field| {
            this.code
                .set("FIELD_TYPE", this.add_function_type(field, "'b ")?);
            this.code.set("FUNC_BODY", this.add_function_body(field)?);
            let has_default = field.is_scalar() && !field.is_optional();
            let default = if has_default {
                ", {{BLDR_DEF_VAL}}"
            } else {
                ""
            };
            this.code.add("#[inline]");
            this.code
                .add("pub fn add_{{FIELD}}(&mut self, {{FIELD}}: {{FIELD_TYPE}}) {");
            this.code.add(format!(
                "    {{{{FUNC_BODY}}}}({{{{STRUCT_TY}}}}::{{{{OFFSET_NAME}}}}, \
                 {{{{FIELD}}}}{default});"
            ));
            this.code.add("}");
            this.code.add("");
            Ok(())
        })?;
        self.code.add_lines(
            r#"
    #[inline]
    pub fn new(_fbb: &'b mut ::flatbuffers::FlatBufferBuilder<'a, A>) -> {{STRUCT_TY}}Builder<'a, 'b, A> {
        let start = _fbb.start_table();
        {{STRUCT_TY}}Builder {
            fbb_: _fbb,
            start_: start,
        }
    }

    #[inline]
    pub fn finish(self) -> ::flatbuffers::WIPOffset<{{STRUCT_TY}}<'a>> {
        let o = self.fbb_.end_table(self.start_);
"#,
        );
        let required = def.fields.iter().filter(|field| field.is_required());
        self.for_table_fields(required, |this, _| {
            this.code
                .add("    self.fbb_.required(o, {{STRUCT_TY}}::{{OFFSET_NAME}},\"{{FIELD}}\");");
            Ok(())
        })?;
        self.code.add_lines(
            r#"
        ::flatbuffers::WIPOffset::new(o.value())
    }
}

"#,
        );
        Ok(())
    }

    fn gen_table_debug(&mut self, def: &'a StructDef) -> Result<(), CodeGenError> {
        self.code.add_lines(
            r#"
impl ::core::fmt::Debug for {{STRUCT_TY}}<'_> {
    fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
        let mut ds = f.debug_struct("{{STRUCT_TY}}");
"#,
        );
        self.for_table_fields(def.fields.iter(), |this, field| {
            let FullType::UnionValue(union) = this.full_type(&field.ty)? else {
                this.code
                    .add("    ds.field(\"{{FIELD}}\", &self.{{FIELD}}());");
                return Ok(());
            };
            this.code.add("    match self.{{DISCRIMINANT}}() {");
            for variant in this.union_variants(union)? {
                this.set_union_variant(union, variant);
                this.code.add_lines(
                    r#"
        {{U_ELEMENT_ENUM_TYPE}} => {
            if let Some(x) = self.{{FIELD}}_as_{{U_ELEMENT_NAME}}() {
                ds.field("{{FIELD}}", &x)
            } else {
                ds.field("{{FIELD}}", &"InvalidFlatbuffer: Union discriminant does not match value.")
            }
        },
"#,
                );
            }
            this.code.add_lines(
                r#"
        _ => {
            let x: Option<()> = None;
            ds.field("{{FIELD}}", &x)
        },
    };
"#,
            );
            Ok(())
        })?;
        self.code.add_lines(
            r#"
        ds.finish()
    }
}
"#,
        );
        Ok(())
    }
}
