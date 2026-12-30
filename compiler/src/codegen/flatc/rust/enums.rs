//! Enums and unions.

use super::super::model::{EnumDef, EnumVal, StructDef, Type};
use super::{is_bit_flags_enum, Generator};
use crate::codegen::CodeGenError;

/// A member of a union other than `NONE`, and its table.
pub(super) type UnionVariant<'a> = (&'a EnumVal, &'a StructDef);

impl<'a> Generator<'a> {
    fn set_enum_value(&mut self, def: &EnumDef, val: &EnumVal) {
        self.code.set("VARIANT", self.namer.variant(val));
        self.code.set("VALUE", def.value_text(val));
    }

    /// An enum declaration, a string lookup table, an enum match function, and
    /// an array of all values.
    pub(super) fn gen_enum(&mut self, def: &'a EnumDef) -> Result<(), CodeGenError> {
        let (Some(min), Some(max)) = (def.min_value(), def.max_value()) else {
            return Err(CodeGenError::Internal(format!(
                "enum '{}' has no values",
                def.name()
            )));
        };
        self.code.add("");
        self.set_access_type(&def.def);
        self.code.set("ENUM_TY", self.namer.type_(def));
        // An enum can be a bool, which is not a valid representation.
        let base_type = def.underlying_type.base_type;
        let base_type = if base_type.is_bool() {
            "u8"
        } else {
            base_type.rust_type()
        };
        self.code.set("BASE_TYPE", base_type);
        let namespace = self.namer.namespace_component(def.name());
        self.code.set("ENUM_NAMESPACE", namespace);
        self.code.set("ENUM_CONSTANT", self.namer.constant(def));
        self.code.set("ENUM_MIN_BASE_VALUE", def.value_text(min));
        self.code.set("ENUM_MAX_BASE_VALUE", def.value_text(max));

        if is_bit_flags_enum(def) {
            self.gen_bit_flags(def);
            self.code.set("INTO_BASE", "self.bits()");
            self.code.set("FROM_BASE", "Self::from_bits_retain(b)");
        } else {
            self.gen_plain_enum(def);
            self.code.set("INTO_BASE", "self.0");
            self.code.set("FROM_BASE", "Self(b)");
        }
        if self.idl.opts.rust_serialize {
            self.gen_enum_serialize(def);
        }
        self.gen_enum_traits();
        if def.is_union {
            self.code.add("");
            self.code
                .add("{{ACCESS_TYPE}} struct {{ENUM_TY}}UnionTableOffset {}");
            if self.idl.opts.generate_object_based_api {
                self.gen_union_object(def)?;
            }
        }
        Ok(())
    }

    /// Flags use the crate bitflags. They are in a module of their own to allow
    /// camel case constants in a smaller scope.
    fn gen_bit_flags(&mut self, def: &EnumDef) {
        self.code.add_lines(
            r#"
#[allow(non_upper_case_globals)]
mod bitflags_{{ENUM_NAMESPACE}} {
    ::flatbuffers::bitflags::bitflags! {
"#,
        );
        self.gen_comment(&def.def.doc_comment, "        ");
        self.code.add_lines(
            r#"
        #[derive(Default, Debug, Clone, Copy, PartialEq)]
        {{ACCESS_TYPE}} struct {{ENUM_TY}}: {{BASE_TYPE}} {
"#,
        );
        for val in &def.vals {
            self.set_enum_value(def, val);
            self.code.increment_indent();
            self.gen_comment(&val.doc_comment, "        ");
            self.code.add("        const {{VARIANT}} = {{VALUE}};");
            self.code.decrement_indent();
        }
        // Upstream always has `pub use`, an error for a private type.
        self.code.add_lines(
            r#"
        }
    }
}

{{ACCESS_TYPE}} use self::bitflags_{{ENUM_NAMESPACE}}::{{ENUM_TY}};

"#,
        );
    }

    /// Enums as in C, which can also have values without a name.
    fn gen_plain_enum(&mut self, def: &EnumDef) {
        self.code.set("ENUM_SIZE", def.vals.len().to_string());
        self.code.set(
            "DEPRECATED",
            "#[deprecated(since = \"2.0.0\", note = \"Use associated constants instead. \
             This will no longer be generated in 2021.\")]",
        );
        self.code.add_lines(
            r#"
{{DEPRECATED}}
pub const ENUM_MIN_{{ENUM_CONSTANT}}: {{BASE_TYPE}} = {{ENUM_MIN_BASE_VALUE}};

{{DEPRECATED}}
pub const ENUM_MAX_{{ENUM_CONSTANT}}: {{BASE_TYPE}} = {{ENUM_MAX_BASE_VALUE}};

{{DEPRECATED}}
#[allow(non_camel_case_types)]
pub const ENUM_VALUES_{{ENUM_CONSTANT}}: [{{ENUM_TY}}; {{ENUM_SIZE}}] = [
"#,
        );
        self.code.increment_indent();
        for val in &def.vals {
            self.set_enum_value(def, val);
            self.code.add("{{ENUM_TY}}::{{VARIANT}},");
        }
        self.code.decrement_indent();
        self.code.add("];");
        self.code.add("");

        self.gen_comment(&def.def.doc_comment, "");
        // The default has to be 0 for structs.
        self.code.add_lines(
            r#"
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(transparent)]
{{ACCESS_TYPE}} struct {{ENUM_TY}}(pub {{BASE_TYPE}});

#[allow(non_upper_case_globals)]
impl {{ENUM_TY}} {
"#,
        );
        self.code.increment_indent();
        for val in &def.vals {
            self.set_enum_value(def, val);
            self.gen_comment(&val.doc_comment, "");
            self.code
                .add("pub const {{VARIANT}}: Self = Self({{VALUE}});");
        }
        self.code.decrement_indent();
        self.code.add_lines(
            r#"

    pub const ENUM_MIN: {{BASE_TYPE}} = {{ENUM_MIN_BASE_VALUE}};
    pub const ENUM_MAX: {{BASE_TYPE}} = {{ENUM_MAX_BASE_VALUE}};
    pub const ENUM_VALUES: &'static [Self] = &[
"#,
        );
        for val in &def.vals {
            self.set_enum_value(def, val);
            self.code.add("        Self::{{VARIANT}},");
        }
        self.code.add_lines(
            r#"
    ];

    /// Returns the variant's name or "" if unknown.
    pub fn variant_name(self) -> Option<&'static str> {
        match self {
"#,
        );
        for val in &def.vals {
            self.set_enum_value(def, val);
            self.code
                .add("            Self::{{VARIANT}} => Some(\"{{VARIANT}}\"),");
        }
        // Unknown variants are printed like "<UNKNOWN 42>".
        self.code.add_lines(
            r#"
            _ => None,
        }
    }
}

impl ::core::fmt::Debug for {{ENUM_TY}} {
    fn fmt(&self, f: &mut ::core::fmt::Formatter) -> ::core::fmt::Result {
        if let Some(name) = self.variant_name() {
            f.write_str(name)
        } else {
            f.write_fmt(format_args!("<UNKNOWN {:?}>", self.0))
        }
    }
}

"#,
        );
    }

    fn gen_enum_serialize(&mut self, def: &EnumDef) {
        self.code.add_lines(
            r#"
impl Serialize for {{ENUM_TY}} {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
"#,
        );
        if is_bit_flags_enum(def) {
            self.code.add_lines(
                r#"
        serializer.serialize_u32(self.bits() as u32)
    }
}

"#,
            );
            return;
        }
        self.code.add_lines(
            r#"
        serializer.serialize_unit_variant("{{ENUM_TY}}", self.0 as u32, self.variant_name().unwrap())
    }
}

impl<'de> serde::Deserialize<'de> for {{ENUM_TY}} {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        for item in {{ENUM_TY}}::ENUM_VALUES {
            if let Some(item_name) = item.variant_name() {
                if item_name == s {
                    return Ok(item.clone());
                }
            }
        }
        Err(serde::de::Error::custom(format!(
            "Unknown {{ENUM_TY}} variant: {s}"
        )))
    }
}

"#,
        );
    }

    /// What the runtime needs to read, write and verify an enum.
    fn gen_enum_traits(&mut self) {
        self.code.add_lines(
            r#"
impl<'a> ::flatbuffers::Follow<'a> for {{ENUM_TY}} {
    type Inner = Self;

    #[inline]
    unsafe fn follow(buf: &'a [u8], loc: usize) -> Self::Inner {
        let b = unsafe { ::flatbuffers::read_scalar_at::<{{BASE_TYPE}}>(buf, loc) };
        {{FROM_BASE}}
    }
}

impl ::flatbuffers::Push for {{ENUM_TY}} {
    type Output = {{ENUM_TY}};

    #[inline]
    unsafe fn push(&self, dst: &mut [u8], _written_len: usize) {
        unsafe { ::flatbuffers::emplace_scalar::<{{BASE_TYPE}}>(dst, {{INTO_BASE}}) };
    }
}

impl ::flatbuffers::EndianScalar for {{ENUM_TY}} {
    type Scalar = {{BASE_TYPE}};

    #[inline]
    fn to_little_endian(self) -> {{BASE_TYPE}} {
        {{INTO_BASE}}.to_le()
    }

    #[inline]
    #[allow(clippy::wrong_self_convention)]
    fn from_little_endian(v: {{BASE_TYPE}}) -> Self {
        let b = {{BASE_TYPE}}::from_le(v);
        {{FROM_BASE}}
    }
}

impl<'a> ::flatbuffers::Verifiable for {{ENUM_TY}} {
    #[inline]
    fn run_verifier(
        v: &mut ::flatbuffers::Verifier, pos: usize
    ) -> Result<(), ::flatbuffers::InvalidFlatbuffer> {
        {{BASE_TYPE}}::run_verifier(v, pos)
    }
}

impl ::flatbuffers::SimpleToVerifyInSlice for {{ENUM_TY}} {}
"#,
        );
    }

    /// The members of the union `ty` other than `NONE`.
    pub(super) fn union_variants(
        &self,
        def: &'a EnumDef,
    ) -> Result<Vec<UnionVariant<'a>>, CodeGenError> {
        let vals = def.vals.iter();
        vals.filter(|val| val.union_type != Type::NONE)
            .map(|val| match self.idl.type_struct(&val.union_type) {
                Some(table) => Ok((val, table)),
                None => Err(CodeGenError::Internal(format!(
                    "union member '{}.{}' is no table",
                    def.name(),
                    val.name
                ))),
            })
            .collect()
    }

    pub(super) fn set_object_variant(&mut self, (val, table): UnionVariant<'_>) {
        // For legacy reasons, enum variants are in their own case while enum
        // native variants are camel case.
        let native = self.namer.legacy_rust_native_variant(val);
        self.code.set("VARIANT_NAME", self.namer.variant(val));
        self.code.set("NATIVE_VARIANT", native);
        self.code.set("U_ELEMENT_NAME", self.namer.method(val));
        let table = self.native_name(&table.def);
        self.code.set("U_ELEMENT_TABLE_TYPE", table);
    }

    fn gen_union_object(&mut self, def: &'a EnumDef) -> Result<(), CodeGenError> {
        let variants = self.union_variants(def)?;
        self.code.set("ENUM_FN", self.namer.function(def));
        self.code.set("ENUM_OTY", self.namer.object_type(def));
        // The spelling of `NONE` is intended.
        self.code.add_lines(
            r#"

#[allow(clippy::upper_case_acronyms)]
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
{{ACCESS_TYPE}} enum {{ENUM_OTY}} {
    NONE,
"#,
        );
        for variant in &variants {
            self.set_object_variant(*variant);
            self.code
                .add("    {{NATIVE_VARIANT}}(alloc::boxed::Box<{{U_ELEMENT_TABLE_TYPE}}>),");
        }
        self.code.add_lines(
            r#"
}

impl Default for {{ENUM_OTY}} {
    fn default() -> Self {
        Self::NONE
    }
}

impl {{ENUM_OTY}} {
    pub fn {{ENUM_FN}}_type(&self) -> {{ENUM_TY}} {
        match self {
            Self::NONE => {{ENUM_TY}}::NONE,
"#,
        );
        for variant in &variants {
            self.set_object_variant(*variant);
            self.code
                .add("            Self::{{NATIVE_VARIANT}}(_) => {{ENUM_TY}}::{{VARIANT_NAME}},");
        }
        self.code.add_lines(
            r#"
        }
    }

    pub fn pack<'b, A: ::flatbuffers::Allocator + 'b>(&self, fbb: &mut ::flatbuffers::FlatBufferBuilder<'b, A>) -> Option<::flatbuffers::WIPOffset<::flatbuffers::UnionWIPOffset>> {
        match self {
            Self::NONE => None,
"#,
        );
        for variant in &variants {
            self.set_object_variant(*variant);
            self.code.add(
                "            Self::{{NATIVE_VARIANT}}(v) => Some(v.pack(fbb).as_union_value()),",
            );
        }
        self.code.add("        }");
        self.code.add("    }");
        for variant in &variants {
            self.set_object_variant(*variant);
            self.code.add_lines(
                r#"

    /// If the union variant matches, return the owned {{U_ELEMENT_TABLE_TYPE}}, setting the union to NONE.
    pub fn take_{{U_ELEMENT_NAME}}(&mut self) -> Option<alloc::boxed::Box<{{U_ELEMENT_TABLE_TYPE}}>> {
        if let Self::{{NATIVE_VARIANT}}(_) = self {
            let v = ::core::mem::replace(self, Self::NONE);
            if let Self::{{NATIVE_VARIANT}}(w) = v {
                Some(w)
            } else {
                unreachable!()
            }
        } else {
            None
        }
    }

    /// If the union variant matches, return a reference to the {{U_ELEMENT_TABLE_TYPE}}.
    pub fn as_{{U_ELEMENT_NAME}}(&self) -> Option<&{{U_ELEMENT_TABLE_TYPE}}> {
        if let Self::{{NATIVE_VARIANT}}(v) = self { Some(v.as_ref()) } else { None }
    }

    /// If the union variant matches, return a mutable reference to the {{U_ELEMENT_TABLE_TYPE}}.
    pub fn as_{{U_ELEMENT_NAME}}_mut(&mut self) -> Option<&mut {{U_ELEMENT_TABLE_TYPE}}> {
        if let Self::{{NATIVE_VARIANT}}(v) = self { Some(v.as_mut()) } else { None }
    }
"#,
            );
        }
        self.code.add("}");
        self.code.add("");
        Ok(())
    }
}
