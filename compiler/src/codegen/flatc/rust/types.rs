//! The Rust types and defaults of fields.

use super::super::base::parse_float;
use super::super::model::{BaseType, EnumDef, FieldDef, StructDef, Type};
use super::Generator;
use crate::codegen::type_map::rust_string_literal;
use crate::codegen::CodeGenError;

/// Upstream `FullType`: every kind of type that a field can have.
#[derive(Clone, Copy)]
pub(super) enum FullType<'a> {
    /// A number or a bool.
    Scalar,
    String,
    Struct(&'a StructDef),
    Table(&'a StructDef),
    EnumKey(&'a EnumDef),
    UnionKey(&'a EnumDef),
    UnionValue(&'a EnumDef),
    VectorOfScalar,
    VectorOfString,
    VectorOfStruct(&'a StructDef),
    VectorOfTable(&'a StructDef),
    VectorOfEnumKey(&'a EnumDef),
    ArrayOfScalar,
    ArrayOfStruct(&'a StructDef),
    ArrayOfEnum(&'a EnumDef),
}

/// What a default is needed for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DefaultContext {
    Builder,
    Accessor,
    Object,
}

/// Table arguments make required fields `Option`, except for scalars.
pub(super) fn is_optional_to_builder(field: &FieldDef) -> bool {
    field.is_optional() || !field.is_scalar()
}

fn unexpected(ty: &Type) -> CodeGenError {
    CodeGenError::Internal(format!("Rust has no type for {ty:?}"))
}

impl<'a> Generator<'a> {
    pub(super) fn full_type(&self, ty: &Type) -> Result<FullType<'a>, CodeGenError> {
        let idl = self.idl;
        if ty.is_series() {
            let element = self.full_type(&ty.vector_type())?;
            return match (ty.is_vector(), element) {
                (true, FullType::Scalar) => Ok(FullType::VectorOfScalar),
                (true, FullType::String) => Ok(FullType::VectorOfString),
                (true, FullType::Struct(def)) => Ok(FullType::VectorOfStruct(def)),
                (true, FullType::Table(def)) => Ok(FullType::VectorOfTable(def)),
                (true, FullType::EnumKey(def)) => Ok(FullType::VectorOfEnumKey(def)),
                (false, FullType::Scalar) => Ok(FullType::ArrayOfScalar),
                (false, FullType::Struct(def)) => Ok(FullType::ArrayOfStruct(def)),
                (false, FullType::EnumKey(def)) => Ok(FullType::ArrayOfEnum(def)),
                _ => Err(unexpected(ty)),
            };
        }
        match (ty.base_type, idl.type_struct(ty), idl.type_enum(ty)) {
            (BaseType::String, ..) => Ok(FullType::String),
            (BaseType::Struct, Some(def), _) if def.fixed => Ok(FullType::Struct(def)),
            (BaseType::Struct, Some(def), _) => Ok(FullType::Table(def)),
            (BaseType::Union, _, Some(def)) => Ok(FullType::UnionValue(def)),
            (base_type, _, Some(def)) if base_type.is_integer() && def.is_union => {
                Ok(FullType::UnionKey(def))
            }
            (base_type, _, Some(def)) if base_type.is_integer() => Ok(FullType::EnumKey(def)),
            (base_type, _, None) if base_type.is_scalar() => Ok(FullType::Scalar),
            _ => Err(unexpected(ty)),
        }
    }

    /// Whether a type needs a lifetime when used in the arguments of a table.
    pub(super) fn needs_lifetime(&self, def: &StructDef) -> Result<bool, CodeGenError> {
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            if !matches!(
                self.full_type(&field.ty)?,
                FullType::Scalar
                    | FullType::EnumKey(_)
                    | FullType::UnionKey(_)
                    | FullType::UnionValue(_)
            ) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Upstream `GetTypeGet`: the type of a struct field.
    pub(super) fn struct_field_type(&self, ty: &Type) -> Result<String, CodeGenError> {
        Ok(match self.full_type(ty)? {
            FullType::Scalar => ty.base_type.rust_type().to_string(),
            FullType::EnumKey(def) => self.wrap_def(&def.def),
            FullType::Struct(def) => self.wrap_def(&def.def),
            FullType::ArrayOfScalar | FullType::ArrayOfEnum(_) | FullType::ArrayOfStruct(_) => {
                let element = self.struct_field_type(&ty.vector_type())?;
                format!("[{element}; {}]", ty.fixed_length)
            }
            _ => return Err(unexpected(ty)),
        })
    }

    pub(super) fn default_value(
        &self,
        field: &FieldDef,
        context: DefaultContext,
    ) -> Result<String, CodeGenError> {
        let full_type = self.full_type(&field.ty)?;
        // Builders and arguments have optional offsets even for fields that are
        // required or have a default. Unions have a `NONE` variant in objects.
        let is_none = match context {
            DefaultContext::Builder => is_optional_to_builder(field),
            DefaultContext::Accessor | DefaultContext::Object => {
                field.is_optional() && !matches!(full_type, FullType::UnionValue(_))
            }
        };
        if is_none {
            return Ok("None".to_string());
        }
        let constant = &field.constant;
        Ok(match full_type {
            FullType::Scalar if field.ty.base_type.is_float() => float_literal(field)?,
            FullType::Scalar if field.ty.base_type.is_bool() => {
                if constant == "0" { "false" } else { "true" }.to_string()
            }
            FullType::Scalar => constant.clone(),
            FullType::EnumKey(def) | FullType::UnionKey(def) => {
                match def.find_by_value(constant) {
                    Some(val) => self.wrap(&def.def.namespace, &self.namer.enum_variant(def, val)),
                    None if constant == "0" => "Default::default()".to_string(),
                    // Several flags. Upstream has the default of the type here,
                    // which is no flag.
                    None if super::is_bit_flags_enum(def) => {
                        format!("{}::from_bits_retain({constant})", self.wrap_def(&def.def))
                    }
                    None => format!("{}({constant})", self.wrap_def(&def.def)),
                }
            }
            FullType::UnionValue(def) => format!("{}::NONE", self.native_name(&def.def)),
            FullType::String => {
                // Required fields have no default in the schema, but objects
                // need one.
                let text = if field.is_required() { "" } else { constant };
                let literal = rust_string_literal(text);
                match context {
                    DefaultContext::Object => {
                        format!("alloc::string::ToString::to_string({literal})")
                    }
                    DefaultContext::Accessor | DefaultContext::Builder => format!("&{literal}"),
                }
            }
            // Vectors only have empty defaults. Required structs and tables have
            // those of their objects.
            FullType::Struct(_)
            | FullType::Table(_)
            | FullType::VectorOfScalar
            | FullType::VectorOfString
            | FullType::VectorOfStruct(_)
            | FullType::VectorOfTable(_)
            | FullType::VectorOfEnumKey(_)
            | FullType::ArrayOfScalar
            | FullType::ArrayOfStruct(_)
            | FullType::ArrayOfEnum(_) => "Default::default()".to_string(),
        })
    }

    /// The type of the elements of the vector or array `ty` in a buffer.
    fn element_type(&self, ty: &Type, lifetime: &str) -> Result<String, CodeGenError> {
        Ok(match self.full_type(ty)? {
            FullType::VectorOfScalar | FullType::ArrayOfScalar => {
                ty.element.rust_type().to_string()
            }
            FullType::VectorOfEnumKey(def) | FullType::ArrayOfEnum(def) => self.wrap_def(&def.def),
            FullType::VectorOfStruct(def) | FullType::ArrayOfStruct(def) => self.wrap_def(&def.def),
            FullType::VectorOfTable(def) => {
                format!(
                    "::flatbuffers::ForwardsUOffset<{}<{lifetime}>>",
                    self.wrap_def(&def.def)
                )
            }
            FullType::VectorOfString => {
                format!("::flatbuffers::ForwardsUOffset<&{lifetime} str>")
            }
            _ => return Err(unexpected(ty)),
        })
    }

    /// Upstream `TableBuilderArgsDefnType`: the type of a field in the arguments
    /// of a table.
    pub(super) fn args_type(&self, field: &FieldDef) -> Result<String, CodeGenError> {
        let ty = match self.full_type(&field.ty)? {
            FullType::Struct(def) => format!("&'a {}", self.wrap_def(&def.def)),
            _ => self.add_function_type(field, "'a")?,
        };
        Ok(if is_optional_to_builder(field) {
            format!("Option<{ty}>")
        } else {
            ty
        })
    }

    /// Upstream `TableBuilderArgsAddFuncType`: the parameter of `add_*`.
    pub(super) fn add_function_type(
        &self,
        field: &FieldDef,
        lifetime: &str,
    ) -> Result<String, CodeGenError> {
        let ty = &field.ty;
        let offset = |ty: &str| format!("::flatbuffers::WIPOffset<{ty}>");
        Ok(match self.full_type(ty)? {
            FullType::Scalar => ty.base_type.rust_type().to_string(),
            FullType::EnumKey(def) | FullType::UnionKey(def) => self.wrap_def(&def.def),
            FullType::Struct(def) => format!("&{}", self.wrap_def(&def.def)),
            FullType::Table(def) => offset(&format!("{}<{lifetime}>", self.wrap_def(&def.def))),
            FullType::String => offset(&format!("&{lifetime} str")),
            FullType::UnionValue(_) => offset("::flatbuffers::UnionWIPOffset"),
            FullType::VectorOfScalar
            | FullType::VectorOfString
            | FullType::VectorOfStruct(_)
            | FullType::VectorOfTable(_)
            | FullType::VectorOfEnumKey(_) => {
                let element = self.element_type(ty, lifetime)?;
                offset(&format!("::flatbuffers::Vector<{lifetime}, {element}>"))
            }
            FullType::ArrayOfScalar | FullType::ArrayOfStruct(_) | FullType::ArrayOfEnum(_) => {
                return Err(unexpected(ty));
            }
        })
    }

    /// Upstream `TableBuilderArgsAddFuncBody`.
    pub(super) fn add_function_body(&self, field: &FieldDef) -> Result<String, CodeGenError> {
        let ty = &field.ty;
        let always = "self.fbb_.push_slot_always";
        let scalar = |name: &str| {
            let slot = if field.is_optional() {
                always
            } else {
                "self.fbb_.push_slot"
            };
            format!("{slot}::<{name}>")
        };
        Ok(match self.full_type(ty)? {
            FullType::Scalar => scalar(ty.base_type.rust_type()),
            FullType::EnumKey(def) | FullType::UnionKey(def) => scalar(&self.wrap_def(&def.def)),
            FullType::Struct(def) => format!("{always}::<&{}>", self.wrap_def(&def.def)),
            FullType::Table(def) => format!(
                "{always}::<::flatbuffers::WIPOffset<{}>>",
                self.wrap_def(&def.def)
            ),
            FullType::UnionValue(_)
            | FullType::String
            | FullType::VectorOfScalar
            | FullType::VectorOfString
            | FullType::VectorOfStruct(_)
            | FullType::VectorOfTable(_)
            | FullType::VectorOfEnumKey(_) => format!("{always}::<::flatbuffers::WIPOffset<_>>"),
            FullType::ArrayOfScalar | FullType::ArrayOfStruct(_) | FullType::ArrayOfEnum(_) => {
                return Err(unexpected(ty));
            }
        })
    }

    /// Upstream `GenTableAccessorFuncReturnType`.
    pub(super) fn accessor_return_type(
        &self,
        field: &FieldDef,
        lifetime: &str,
    ) -> Result<String, CodeGenError> {
        let ty = &field.ty;
        let name = match self.full_type(ty)? {
            FullType::Scalar => ty.base_type.rust_type().to_string(),
            FullType::EnumKey(def) | FullType::UnionKey(def) => self.wrap_def(&def.def),
            FullType::Struct(def) => format!("&{lifetime} {}", self.wrap_def(&def.def)),
            FullType::Table(def) => format!("{}<{lifetime}>", self.wrap_def(&def.def)),
            FullType::UnionValue(_) => format!("::flatbuffers::Table<{lifetime}>"),
            FullType::String => format!("&{lifetime} str"),
            FullType::VectorOfScalar
            | FullType::VectorOfString
            | FullType::VectorOfStruct(_)
            | FullType::VectorOfTable(_)
            | FullType::VectorOfEnumKey(_) => {
                let element = self.element_type(ty, lifetime)?;
                format!("::flatbuffers::Vector<{lifetime}, {element}>")
            }
            FullType::ArrayOfScalar | FullType::ArrayOfStruct(_) | FullType::ArrayOfEnum(_) => {
                return Err(unexpected(ty));
            }
        };
        Ok(if field.is_optional() {
            format!("Option<{name}>")
        } else {
            name
        })
    }

    /// Upstream `FollowType`: the type with which a field is read.
    pub(super) fn follow_type(&self, ty: &Type, lifetime: &str) -> Result<String, CodeGenError> {
        let forwards = |ty: &str| format!("::flatbuffers::ForwardsUOffset<{ty}>");
        let vector = |ty: &str| forwards(&format!("::flatbuffers::Vector<{lifetime}, {ty}>"));
        Ok(match self.full_type(ty)? {
            FullType::Scalar => ty.base_type.rust_type().to_string(),
            FullType::EnumKey(def) | FullType::UnionKey(def) => self.wrap_def(&def.def),
            FullType::Struct(def) => self.wrap_def(&def.def),
            FullType::Table(def) => forwards(&self.wrap_def(&def.def)),
            FullType::UnionValue(_) => forwards(&format!("::flatbuffers::Table<{lifetime}>")),
            FullType::String => forwards("&str"),
            FullType::VectorOfTable(def) => vector(&forwards(&self.wrap_def(&def.def))),
            FullType::VectorOfScalar
            | FullType::VectorOfString
            | FullType::VectorOfStruct(_)
            | FullType::VectorOfEnumKey(_) => vector(&self.element_type(ty, lifetime)?),
            FullType::ArrayOfScalar | FullType::ArrayOfStruct(_) | FullType::ArrayOfEnum(_) => {
                return Err(unexpected(ty));
            }
        })
    }

    /// Upstream `ObjectFieldType`: the type of a field in the object API. The
    /// key of a union has none, since it is part of the union.
    pub(super) fn object_field_type(
        &self,
        field: &FieldDef,
        in_a_table: bool,
    ) -> Result<String, CodeGenError> {
        let ty = &field.ty;
        let vector = |ty: &str| format!("alloc::vec::Vec<{ty}>");
        let array = |name: &str| format!("[{name}; {}]", ty.fixed_length);
        let name = match self.full_type(ty)? {
            FullType::Scalar => ty.base_type.rust_type().to_string(),
            FullType::String => "alloc::string::String".to_string(),
            FullType::Struct(def) => self.native_name(&def.def),
            // Tables can contain themselves.
            FullType::Table(def) => {
                format!("alloc::boxed::Box<{}>", self.native_name(&def.def))
            }
            FullType::UnionKey(_) => return Ok(String::new()),
            FullType::UnionValue(def) => return Ok(self.native_name(&def.def)),
            FullType::EnumKey(def) => self.wrap_def(&def.def),
            FullType::VectorOfEnumKey(def) => vector(&self.wrap_def(&def.def)),
            FullType::VectorOfScalar => vector(ty.element.rust_type()),
            FullType::VectorOfString => vector("alloc::string::String"),
            FullType::VectorOfTable(def) | FullType::VectorOfStruct(def) => {
                vector(&self.native_name(&def.def))
            }
            FullType::ArrayOfEnum(def) => array(&self.wrap_def(&def.def)),
            FullType::ArrayOfStruct(def) => array(&self.native_name(&def.def)),
            FullType::ArrayOfScalar => array(ty.element.rust_type()),
        };
        Ok(if in_a_table && field.is_optional() {
            format!("Option<{name}>")
        } else {
            name
        })
    }
}

/// The default of a float field. Upstream copies numbers that Rust does not
/// have, such as `.5`, `0x1.8p1` and `1e999`.
fn float_literal(field: &FieldDef) -> Result<String, CodeGenError> {
    let constant = field.constant.as_str();
    let value = parse_float(constant).ok_or_else(|| {
        CodeGenError::Internal(format!(
            "field '{}' has the invalid float default '{constant}'",
            field.name()
        ))
    })?;
    let ty = field.ty.base_type.rust_type();
    let is_single = field.ty.base_type == BaseType::Float;
    let is_infinite = value.is_infinite() || (is_single && (value as f32).is_infinite());
    Ok(if value.is_nan() {
        format!("{ty}::NAN")
    } else if is_infinite && value > 0.0 {
        format!("{ty}::INFINITY")
    } else if is_infinite {
        format!("{ty}::NEG_INFINITY")
    } else if is_rust_float(constant) {
        constant.to_string()
    } else {
        format!("{value:?}")
    })
}

/// Whether `text` is a float literal of Rust.
fn is_rust_float(text: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let unsigned = text.strip_prefix('-').unwrap_or(text);
    let (mantissa, exponent) = match unsigned.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (unsigned, None),
    };
    let has_exponent = exponent.is_some();
    let is_exponent = |text: &str| digits(text.strip_prefix(['+', '-']).unwrap_or(text));
    exponent.is_none_or(is_exponent)
        && match mantissa.split_once('.') {
            Some((whole, "")) => digits(whole) && !has_exponent,
            Some((whole, fraction)) => digits(whole) && digits(fraction),
            None => digits(mantissa) && has_exponent,
        }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_float_literals_of_rust() {
        // Arrange
        let valid = ["1.0", "-1.5", "3.", "1e5", "2.5E-3"];
        let invalid = [".5", "+1.0", "1.e5", "0x1.8p1", "1", "", "1.5e"];

        for (texts, expected) in [(&valid[..], true), (&invalid[..], false)] {
            for text in texts {
                // Act
                let actual = is_rust_float(text);

                // Assert
                assert_eq!(actual, expected, "{text}");
            }
        }
    }
}
