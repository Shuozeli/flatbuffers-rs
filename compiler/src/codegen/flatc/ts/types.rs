//! Names of types, getters, defaults and arguments.

use std::collections::BTreeSet;

use super::super::base::escape_string;
use super::super::model::{BaseType, EnumDef, EnumVal, FieldDef, Type};
use super::imports::Imports;
use super::{unexpected_type, Generator};
use crate::codegen::CodeGenError;

type Text = Result<String, CodeGenError>;

pub(super) fn is_long(base_type: BaseType) -> bool {
    matches!(base_type, BaseType::Long | BaseType::ULong)
}

/// Upstream `HasDefaultValue`.
pub(super) fn has_default_value(field: &FieldDef) -> bool {
    match field.ty.base_type {
        BaseType::Union | BaseType::Struct => false,
        BaseType::Array => true,
        BaseType::Vector => field.constant == "[]",
        BaseType::String => field.has_default_string,
        _ => field.constant != "null",
    }
}

/// Upstream `HasNullDefault`.
pub(super) fn has_null_default(field: &FieldDef) -> bool {
    field.is_optional() && field.constant == "null"
}

pub(super) fn has_string_member(union: &EnumDef) -> bool {
    let mut members = union.vals.iter().filter(|val| val.is_non_zero());
    members.any(|val| val.union_type.is_string())
}

/// The type of the members of a union without any. Upstream leaves it out, which
/// is a syntax error.
const NO_MEMBERS: &str = "never";

impl Generator<'_> {
    /// The integer that a union discriminator is stored as, upstream
    /// `GetUnionUnderlyingType` and `GetUnderlyingVectorType`.
    pub(super) fn stored_type(&self, ty: &Type) -> Type {
        if ty.base_type != BaseType::UType {
            return *ty;
        }
        match self.idl.type_enum(ty).map(|def| def.underlying_type) {
            Some(stored) if stored.base_type != BaseType::UType => stored,
            _ => Type::scalar(BaseType::UChar),
        }
    }

    /// Upstream `GenType`: the part of the name of runtime methods.
    pub(super) fn gen_type(&self, ty: &Type) -> &'static str {
        match self.stored_type(ty).base_type {
            BaseType::Bool | BaseType::Char => "Int8",
            BaseType::UType | BaseType::UChar => "Uint8",
            BaseType::Short => "Int16",
            BaseType::UShort => "Uint16",
            BaseType::Int => "Int32",
            BaseType::UInt => "Uint32",
            BaseType::Long => "Int64",
            BaseType::ULong => "Uint64",
            BaseType::Float => "Float32",
            BaseType::Double => "Float64",
            BaseType::String => "String",
            BaseType::Vector => self.gen_type(&ty.vector_type()),
            BaseType::None
            | BaseType::Struct
            | BaseType::Union
            | BaseType::Array
            | BaseType::Vector64 => "flatbuffers.Table",
        }
    }

    /// Upstream `GenGetter`. `arguments` has its parentheses.
    pub(super) fn gen_getter(&self, ty: &Type, arguments: &str) -> Text {
        Ok(match ty.base_type {
            BaseType::String => format!("this.bb!.__string{arguments}"),
            BaseType::Struct => format!("this.bb!.__struct{arguments}"),
            BaseType::Union if has_string_member(self.type_enum(ty)?) => {
                format!("this.bb!.__union_with_string{arguments}")
            }
            BaseType::Union => format!("this.bb!.__union{arguments}"),
            BaseType::Vector => self.gen_getter(&ty.vector_type(), arguments)?,
            BaseType::Bool => format!("!!this.bb!.readInt8{arguments}"),
            _ => format!("this.bb!.read{}{arguments}", self.gen_type(ty)),
        })
    }

    /// Upstream `GenDefaultValue`. `fixed` is set for a field of a struct.
    pub(super) fn gen_default_value(
        &self,
        field: &FieldDef,
        fixed: bool,
        imports: &mut Imports,
    ) -> Text {
        if field.is_scalar_optional() {
            return Ok(self.null.to_string());
        }
        let ty = &field.ty;
        if let Some(enum_def) = self.idl.type_enum(ty) {
            match ty.base_type {
                BaseType::Union | BaseType::Vector => {}
                BaseType::Array => {
                    let name = self.import_enum(imports, &enum_def.def.namespace, ty)?.name;
                    let value = self.enum_member(enum_def, &field.constant)?;
                    let element = format!("{name}.{value}");
                    let elements = vec![element; ty.fixed_length as usize];
                    return Ok(format!("[{}]", elements.join(", ")));
                }
                // TypeScript has no enums of `bigint`.
                BaseType::Long | BaseType::ULong => {
                    return Ok(format!("BigInt('{}')", field.constant));
                }
                _ => {
                    let name = self.import_enum(imports, &enum_def.def.namespace, ty)?.name;
                    // Upstream has the first member instead of a combination of
                    // flags or none of them, which is another value.
                    if !fixed && enum_def.find_by_value(&field.constant).is_none() {
                        return Ok(format!("{} as {name}", field.constant));
                    }
                    let value = self.enum_member(enum_def, &field.constant)?;
                    return Ok(format!("{name}.{value}"));
                }
            }
        }
        Ok(match ty.base_type {
            BaseType::Bool if field.constant == "0" => "false".to_string(),
            BaseType::Bool => "true".to_string(),
            BaseType::String if has_default_value(field) => escape_string(&field.constant),
            // Upstream always has `null` for a string, which does not compile
            // with --ts-undefined-for-optionals.
            BaseType::String | BaseType::Union | BaseType::Struct => self.null.to_string(),
            BaseType::Array | BaseType::Vector => "[]".to_string(),
            BaseType::Long | BaseType::ULong => format!("BigInt('{}')", field.constant),
            _ => match field.constant.as_str() {
                "nan" | "+nan" | "-nan" => "NaN".to_string(),
                "inf" | "+inf" | "infinity" | "+infinity" => "Infinity".to_string(),
                "-inf" | "-infinity" => "-Infinity".to_string(),
                constant => constant.to_string(),
            },
        })
    }

    /// The member with the value `constant`, or else the first one.
    fn enum_member(&self, enum_def: &EnumDef, constant: &str) -> Text {
        let val = enum_def
            .find_by_value(constant)
            .or_else(|| enum_def.min_value())
            .ok_or_else(|| unexpected_type(&enum_def.def))?;
        Ok(self.namer.variant(val))
    }

    /// Upstream `GenTypeName`: the type of a value that is read, or of an
    /// argument for a builder if `input` is set.
    pub(super) fn gen_type_name(
        &self,
        imports: &mut Imports,
        dependent: &[String],
        ty: &Type,
        input: bool,
        allow_null: bool,
    ) -> Text {
        let name = match ty.base_type {
            BaseType::String if !input => "string|Uint8Array".to_string(),
            BaseType::Struct if !input => self.import_struct(imports, dependent, ty)?.name,
            BaseType::Bool => "boolean".to_string(),
            BaseType::Long | BaseType::ULong => "bigint".to_string(),
            BaseType::Array if is_long(ty.element) => "bigint[]".to_string(),
            BaseType::Array if ty.element != BaseType::Struct => "number[]".to_string(),
            BaseType::Array if self.idl.opts.generate_object_based_api => {
                format!("(any|{})[]", self.struct_name(self.type_struct(ty)?, true))
            }
            BaseType::Array => "any[]".to_string(),
            base_type if !base_type.is_scalar() => {
                return Ok("flatbuffers.Offset".to_string());
            }
            _ if ty.enum_def.is_some() => self.import_enum(imports, dependent, ty)?.name,
            _ => "number".to_string(),
        };
        Ok(if allow_null {
            format!("{name}|{}", self.null)
        } else {
            name
        })
    }

    /// Upstream `GenWriteMethod`: the name of a value in the methods that write
    /// one. There are only signed ones.
    pub(super) fn gen_write_method(&self, ty: &Type) -> &'static str {
        match self.stored_type(ty).base_type {
            BaseType::UType | BaseType::UChar => "Int8",
            BaseType::UShort => "Int16",
            BaseType::UInt => "Int32",
            BaseType::ULong => "Int64",
            base_type if base_type.is_scalar() => self.gen_type(ty),
            _ if self.idl.is_struct(ty) => "Struct",
            _ => "Offset",
        }
    }

    /// Upstream `GenUnionGenericTypeTS`.
    pub(super) fn union_generic_type(union: &EnumDef) -> &'static str {
        if has_string_member(union) {
            "any|string"
        } else {
            "any"
        }
    }

    /// The types of the members of a union, such as `A|B|string`: upstream
    /// `GenUnionTypeTS` and `GenObjApiUnionTypeTS`.
    pub(super) fn union_members_type(
        &self,
        imports: &mut Imports,
        dependent: &[String],
        union: &EnumDef,
        object_api: bool,
    ) -> Text {
        let mut types = BTreeSet::new();
        for val in union
            .vals
            .iter()
            .filter(|val| val.is_non_zero() && val.union_type.base_type != BaseType::None)
        {
            types.insert(self.union_member_type(imports, dependent, union, val, object_api)?);
        }
        let types = types.into_iter().collect::<Vec<_>>().join("|");
        Ok(if types.is_empty() {
            NO_MEMBERS.to_string()
        } else {
            types
        })
    }

    fn union_member_type(
        &self,
        imports: &mut Imports,
        dependent: &[String],
        union: &EnumDef,
        val: &EnumVal,
        object_api: bool,
    ) -> Text {
        match val.union_type.base_type {
            BaseType::String => Ok("string".to_string()),
            BaseType::Struct => {
                let import = self.import_struct(imports, dependent, &val.union_type)?;
                Ok(if object_api {
                    import.object_name
                } else {
                    import.name
                })
            }
            // `NONE`, which is 1 with `bit_flags`. A leading `|` is allowed.
            BaseType::None => Ok(String::new()),
            _ => Err(unexpected_type(&union.def)),
        }
    }
}
