//! Structs and their object API.

use super::super::model::{FieldDef, StructDef};
use super::types::{DefaultContext, FullType};
use super::Generator;
use crate::codegen::CodeGenError;

impl<'a> Generator<'a> {
    /// Run `gen` for every field, indented by one level.
    fn for_struct_fields(
        &mut self,
        def: &'a StructDef,
        mut gen: impl FnMut(&mut Self, &'a FieldDef) -> Result<(), CodeGenError>,
    ) -> Result<(), CodeGenError> {
        let mut offset = 0;
        for field in &def.fields {
            let field_type = self.struct_field_type(&field.ty)?;
            self.code.set("FIELD_TYPE", field_type);
            let object_type = self.object_field_type(field, false)?;
            self.code.set("FIELD_OTY", object_type);
            self.code.set("FIELD", self.namer.field(field));
            self.code.set("FIELD_OFFSET", offset.to_string());
            let size = self.idl.inline_size(&field.ty);
            self.code.set("FIELD_SIZE", size.to_string());
            let is_reference = self.idl.is_struct(&field.ty) || field.ty.is_array();
            self.code.set("REF", if is_reference { "&" } else { "" });
            self.code.increment_indent();
            gen(self, field)?;
            self.code.decrement_indent();
            offset += size + field.padding;
        }
        Ok(())
    }

    /// Run `gen` for every field with nothing but a line to add.
    fn add_for_struct_fields(
        &mut self,
        def: &'a StructDef,
        line: &str,
    ) -> Result<(), CodeGenError> {
        self.for_struct_fields(def, |this, _| {
            this.code.add(line);
            Ok(())
        })
    }

    /// An accessor struct with a constructor. It is an array of bytes, since the
    /// data may have another endianness and alignment. `PartialEq` can be
    /// derived for that, unlike `PartialOrd`.
    pub(super) fn gen_struct(&mut self, def: &'a StructDef) -> Result<(), CodeGenError> {
        self.code.add("");
        self.set_access_type(&def.def);
        self.gen_comment(&def.def.doc_comment, "");
        self.code.set("ALIGN", def.minalign.to_string());
        self.code.set("STRUCT_TY", self.namer.type_(def));
        self.code.set("STRUCT_SIZE", def.bytesize.to_string());
        self.code.add_lines(
            r#"
// struct {{STRUCT_TY}}, aligned to {{ALIGN}}
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq)]
{{ACCESS_TYPE}} struct {{STRUCT_TY}}(pub [u8; {{STRUCT_SIZE}}]);

impl Default for {{STRUCT_TY}} {
    fn default() -> Self {
        Self([0; {{STRUCT_SIZE}}])
    }
}

impl ::core::fmt::Debug for {{STRUCT_TY}} {
    fn fmt(&self, f: &mut ::core::fmt::Formatter) -> ::core::fmt::Result {
        f.debug_struct("{{STRUCT_TY}}")
"#,
        );
        let debug_field = "        .field(\"{{FIELD}}\", &self.{{FIELD}}())";
        self.add_for_struct_fields(def, debug_field)?;
        self.code.add_lines(
            r#"
            .finish()
    }
}

impl ::flatbuffers::SimpleToVerifyInSlice for {{STRUCT_TY}} {}

impl<'a> ::flatbuffers::Follow<'a> for {{STRUCT_TY}} {
    type Inner = &'a {{STRUCT_TY}};

    #[inline]
    unsafe fn follow(buf: &'a [u8], loc: usize) -> Self::Inner {
        unsafe { <&'a {{STRUCT_TY}}>::follow(buf, loc) }
    }
}

impl<'a> ::flatbuffers::Follow<'a> for &'a {{STRUCT_TY}} {
    type Inner = &'a {{STRUCT_TY}};

    #[inline]
    unsafe fn follow(buf: &'a [u8], loc: usize) -> Self::Inner {
        unsafe { ::flatbuffers::follow_cast_ref::<{{STRUCT_TY}}>(buf, loc) }
    }
}

impl<'b> ::flatbuffers::Push for {{STRUCT_TY}} {
    type Output = {{STRUCT_TY}};

    #[inline]
    unsafe fn push(&self, dst: &mut [u8], _written_len: usize) {
        let src = unsafe { ::core::slice::from_raw_parts(self as *const {{STRUCT_TY}} as *const u8, <Self as ::flatbuffers::Push>::size()) };
        dst.copy_from_slice(src);
    }

    #[inline]
    fn alignment() -> ::flatbuffers::PushAlignment {
        ::flatbuffers::PushAlignment::new({{ALIGN}})
    }
}

impl<'a> ::flatbuffers::Verifiable for {{STRUCT_TY}} {
    #[inline]
    fn run_verifier(
        v: &mut ::flatbuffers::Verifier, pos: usize
    ) -> Result<(), ::flatbuffers::InvalidFlatbuffer> {
        v.in_buffer::<Self>(pos)
    }
}

"#,
        );
        if self.idl.opts.rust_serialize {
            self.gen_struct_serialize(def)?;
        }
        self.gen_struct_constructor(def)?;
        if self.idl.opts.generate_name_strings {
            self.gen_fully_qualified_name_getter(&def.def);
        }
        self.for_struct_fields(def, Self::gen_struct_accessors)?;
        if self.idl.opts.generate_object_based_api {
            self.gen_struct_unpack(def)?;
        }
        self.code.add("}");
        if self.idl.opts.generate_object_based_api {
            self.gen_struct_object(def)?;
        }
        Ok(())
    }

    fn gen_struct_serialize(&mut self, def: &'a StructDef) -> Result<(), CodeGenError> {
        self.code.set("NUM_FIELDS", def.fields.len().to_string());
        self.code
            .set("MAYBE_MUT", if def.fields.is_empty() { "" } else { "mut " });
        self.code.add_lines(
            r#"
impl Serialize for {{STRUCT_TY}} {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
    let {{MAYBE_MUT}}s = serializer.serialize_struct("{{STRUCT_TY}}", {{NUM_FIELDS}})?;
"#,
        );
        let line = "    s.serialize_field(\"{{FIELD}}\", &self.{{FIELD}}())?;";
        self.add_for_struct_fields(def, line)?;
        self.code.add_lines(
            r#"
        s.end()
    }
}

"#,
        );
        Ok(())
    }

    /// A constructor that takes all fields as arguments.
    fn gen_struct_constructor(&mut self, def: &'a StructDef) -> Result<(), CodeGenError> {
        self.code.add_lines(
            r#"
impl<'a> {{STRUCT_TY}} {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
"#,
        );
        self.add_for_struct_fields(def, "    {{FIELD}}: {{REF}}{{FIELD_TYPE}},")?;
        self.code.add("    ) -> Self {");
        self.code
            .add("        let mut s = Self([0; {{STRUCT_SIZE}}]);");
        self.add_for_struct_fields(def, "    s.set_{{FIELD}}({{FIELD}});")?;
        self.code.add_lines(
            r#"
        s
    }

"#,
        );
        Ok(())
    }

    fn gen_struct_accessors(&mut self, field: &'a FieldDef) -> Result<(), CodeGenError> {
        self.gen_comment(&field.def.doc_comment, "");
        let full_type = self.full_type(&field.ty)?;
        let (getter, setter) = match full_type {
            FullType::Struct(_) => (STRUCT_GETTER, STRUCT_SETTER),
            FullType::ArrayOfScalar => (ARRAY_GETTER, SCALAR_ARRAY_SETTER),
            FullType::ArrayOfEnum(_) | FullType::ArrayOfStruct(_) => (ARRAY_GETTER, ARRAY_SETTER),
            _ => (SCALAR_GETTER, SCALAR_SETTER),
        };
        if field.ty.is_array() {
            let item = self.struct_field_type(&field.ty.vector_type())?;
            self.code.set("ARRAY_ITEM", item);
            self.code
                .set("ARRAY_SIZE", field.ty.fixed_length.to_string());
        }
        self.code.add_lines(getter);
        self.code.add_lines(setter);
        if field.key {
            self.gen_key_field_methods(field)?;
        }
        Ok(())
    }

    fn gen_struct_unpack(&mut self, def: &'a StructDef) -> Result<(), CodeGenError> {
        self.code.set("STRUCT_OTY", self.namer.object_type(def));
        self.code
            .add("    pub fn unpack(&self) -> {{STRUCT_OTY}} {");
        self.code.add("        {{STRUCT_OTY}} {");
        self.for_struct_fields(def, |this, field| {
            this.code.add(match this.full_type(&field.ty)? {
                FullType::ArrayOfStruct(_) => {
                    "    {{FIELD}}: { let {{FIELD}} = self.{{FIELD}}(); \
                     ::flatbuffers::array_init(|i| {{FIELD}}.get(i).unpack()) },"
                }
                FullType::ArrayOfScalar | FullType::ArrayOfEnum(_) => {
                    "        {{FIELD}}: self.{{FIELD}}().into(),"
                }
                FullType::Struct(_) => "        {{FIELD}}: self.{{FIELD}}().unpack(),",
                _ => "        {{FIELD}}: self.{{FIELD}}(),",
            });
            Ok(())
        })?;
        self.code.add("        }");
        self.code.add("    }");
        Ok(())
    }

    fn gen_struct_object(&mut self, def: &'a StructDef) -> Result<(), CodeGenError> {
        self.code.add_lines(
            r#"

#[derive(Debug, Clone, PartialEq)]
{{ACCESS_TYPE}} struct {{STRUCT_OTY}} {
"#,
        );
        self.add_for_struct_fields(def, "pub {{FIELD}}: {{FIELD_OTY}},")?;
        // `Default` cannot be derived for arrays with more than 32 elements.
        self.code.add_lines(
            r#"
}
impl Default for {{STRUCT_OTY}} {
    fn default() -> Self {
        Self {
"#,
        );
        self.for_struct_fields(def, |this, field| {
            let element = field.ty.element;
            let value = match this.full_type(&field.ty)? {
                FullType::ArrayOfScalar => {
                    let zero = if element.is_bool() {
                        "false"
                    } else if element.is_float() {
                        "0.0"
                    } else {
                        "0"
                    };
                    format!("[{zero}; {}]", field.ty.fixed_length)
                }
                FullType::ArrayOfEnum(_) | FullType::ArrayOfStruct(_) => {
                    "::flatbuffers::array_init(|_| Default::default())".to_string()
                }
                _ => this.default_value(field, DefaultContext::Object)?,
            };
            this.code.add(format!("        {{{{FIELD}}}}: {value},"));
            Ok(())
        })?;
        self.code.add_lines(
            r#"
        }
    }
}

impl {{STRUCT_OTY}} {
    pub fn pack(&self) -> {{STRUCT_TY}} {
        {{STRUCT_TY}}::new(
"#,
        );
        self.for_struct_fields(def, |this, field| {
            this.code.add(match this.full_type(&field.ty)? {
                FullType::Struct(_) => "        &self.{{FIELD}}.pack(),",
                FullType::ArrayOfStruct(_) => {
                    "        &::flatbuffers::array_init(|i| self.{{FIELD}}[i].pack()),"
                }
                FullType::ArrayOfScalar | FullType::ArrayOfEnum(_) => "        &self.{{FIELD}},",
                _ => "        self.{{FIELD}},",
            });
            Ok(())
        })?;
        self.code.add_lines(
            r#"
        )
    }
}
"#,
        );
        Ok(())
    }
}

const STRUCT_GETTER: &str = r#"
pub fn {{FIELD}}(&self) -> &{{FIELD_TYPE}} {
    // Safety:
    // Created from a valid Table for this object
    // Which contains a valid struct in this slot
    unsafe { &*(self.0[{{FIELD_OFFSET}}..].as_ptr() as *const {{FIELD_TYPE}}) }
}

"#;

const ARRAY_GETTER: &str = r#"
pub fn {{FIELD}}(&'a self) -> ::flatbuffers::Array<'a, {{ARRAY_ITEM}}, {{ARRAY_SIZE}}> {
    // Safety:
    // Created from a valid Table for this object
    // Which contains a valid array in this slot
    use ::flatbuffers::Follow;
    unsafe { ::flatbuffers::Array::follow(&self.0, {{FIELD_OFFSET}}) }
}

"#;

const SCALAR_GETTER: &str = r#"
pub fn {{FIELD}}(&self) -> {{FIELD_TYPE}} {
    let mut mem = ::core::mem::MaybeUninit::<<{{FIELD_TYPE}} as ::flatbuffers::EndianScalar>::Scalar>::uninit();
    // Safety:
    // Created from a valid Table for this object
    // Which contains a valid value in this slot
    ::flatbuffers::EndianScalar::from_little_endian(unsafe {
        ::core::ptr::copy_nonoverlapping(
            self.0[{{FIELD_OFFSET}}..].as_ptr(),
            mem.as_mut_ptr() as *mut u8,
            ::core::mem::size_of::<<{{FIELD_TYPE}} as ::flatbuffers::EndianScalar>::Scalar>(),
        );
        mem.assume_init()
    })
}

"#;

const STRUCT_SETTER: &str = r#"
#[allow(clippy::identity_op)]
pub fn set_{{FIELD}}(&mut self, x: &{{FIELD_TYPE}}) {
    self.0[{{FIELD_OFFSET}}..{{FIELD_OFFSET}} + {{FIELD_SIZE}}].copy_from_slice(&x.0)
}

"#;

const SCALAR_ARRAY_SETTER: &str = r#"
pub fn set_{{FIELD}}(&mut self, items: &{{FIELD_TYPE}}) {
    // Safety:
    // Created from a valid Table for this object
    // Which contains a valid array in this slot
    unsafe { ::flatbuffers::emplace_scalar_array(&mut self.0, {{FIELD_OFFSET}}, items) };
}

"#;

const ARRAY_SETTER: &str = r#"
pub fn set_{{FIELD}}(&mut self, x: &{{FIELD_TYPE}}) {
    // Safety:
    // Created from a valid Table for this object
    // Which contains a valid array in this slot
    unsafe {
        ::core::ptr::copy(
            x.as_ptr() as *const u8,
            self.0.as_mut_ptr().add({{FIELD_OFFSET}}),
            {{FIELD_SIZE}},
        );
    }
}

"#;

const SCALAR_SETTER: &str = r#"
pub fn set_{{FIELD}}(&mut self, x: {{FIELD_TYPE}}) {
    let x_le = ::flatbuffers::EndianScalar::to_little_endian(x);
    // Safety:
    // Created from a valid Table for this object
    // Which contains a valid value in this slot
    unsafe {
        ::core::ptr::copy_nonoverlapping(
            &x_le as *const _ as *const u8,
            self.0[{{FIELD_OFFSET}}..].as_mut_ptr(),
            ::core::mem::size_of::<<{{FIELD_TYPE}} as ::flatbuffers::EndianScalar>::Scalar>(),
        );
    }
}

"#;
