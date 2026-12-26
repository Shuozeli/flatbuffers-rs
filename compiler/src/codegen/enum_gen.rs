use std::collections::HashSet;

use crate::schema::resolved::{ResolvedEnum, ResolvedSchema};
use crate::schema::BaseType;

use super::type_map;
use super::union_variant_type_index;
use super::{type_visibility, CodeGenError, CodeGenOptions};
use crate::codegen::code_writer::CodeWriter;

/// Check if an enum has a specific attribute (e.g., "bit_flags").
fn has_attribute(enum_def: &ResolvedEnum, key: &str) -> bool {
    enum_def
        .attributes
        .as_ref()
        .is_some_and(|attrs| attrs.has(key))
}

/// Generate Rust code for the enum at `schema.enums[index]`.
pub fn generate(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    index: usize,
    opts: &CodeGenOptions,
) -> Result<(), CodeGenError> {
    let enum_def = &schema.enums[index];
    let is_bitflags = has_attribute(enum_def, "bit_flags");

    if is_bitflags {
        generate_bitflags(w, enum_def, opts)?;
    } else {
        generate_regular(w, enum_def, opts)?;
    }

    // Object API: generate union T enum for union types
    if opts.gen_object_api && enum_def.is_union {
        w.blank();
        gen_union_object_api(w, schema, index, opts)?;
    }
    Ok(())
}

/// Generate a bitflags enum using the `bitflags!` macro.
fn generate_bitflags(
    w: &mut CodeWriter,
    enum_def: &ResolvedEnum,
    opts: &CodeGenOptions,
) -> Result<(), CodeGenError> {
    let name = &enum_def.name;
    let vis = type_visibility(enum_def.attributes.as_ref(), opts);
    let underlying_bt = enum_def.underlying_type.base_type;
    let rust_type = type_map::scalar_rust_type(underlying_bt);
    let mod_name = format!("bitflags_{}", type_map::to_rust_snake_case(name));

    // Wrap in a private module to avoid name conflicts with the bitflags! macro
    w.line("#[allow(non_upper_case_globals)]");
    w.block(&format!("mod {mod_name}"), |w| {
        // bitflags! macro invocation
        w.block("::flatbuffers::bitflags::bitflags!", |w| {
            type_map::gen_rust_doc_comment(w, enum_def.documentation.as_ref());

            w.line("#[derive(Default, Debug, Clone, Copy, PartialEq)]");
            w.block(&format!("pub struct {name}: {rust_type}"), |w| {
                for val in &enum_def.values {
                    let vname = &val.name;
                    let bit_val = type_map::format_default_integer(val.value, underlying_bt);
                    type_map::gen_rust_doc_comment(w, val.documentation.as_ref());
                    w.line(&format!("const {vname} = {bit_val};"));
                }
            });
        });
    });
    w.line(&format!("{vis} use self::{mod_name}::{name};"));

    if opts.rust_serialize {
        w.blank();
        w.block(&format!("impl ::serde::Serialize for {name}"), |w| {
            w.block(
                "fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>\nwhere S: ::serde::Serializer",
                |w| {
                    w.line(&format!("serializer.serialize_{rust_type}(self.bits())"));
                },
            );
        });

        w.blank();
        w.block(&format!("impl<'de> ::serde::Deserialize<'de> for {name}"), |w| {
            w.block(
                "fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>\nwhere D: ::serde::Deserializer<'de>",
                |w| {
                    w.line(&format!("let b = {rust_type}::deserialize(deserializer)?;"));
                    w.line("Ok(Self::from_bits_retain(b))");
                },
            );
        });
    }

    w.blank();

    // Follow impl - uses from_bits_retain instead of Self()
    w.block(
        &format!("impl<'a> ::flatbuffers::Follow<'a> for {name}"),
        |w| {
            w.line("type Inner = Self;");
            w.line("#[inline]");
            w.block(
                "unsafe fn follow(buf: &'a [u8], loc: usize) -> Self::Inner",
                |w| {
                    w.line(&format!(
                        "let b = unsafe {{ ::flatbuffers::read_scalar_at::<{rust_type}>(buf, loc) }};"
                    ));
                    w.line("Self::from_bits_retain(b)");
                },
            );
        },
    );
    w.blank();

    // Push impl - uses .bits() instead of .0
    w.block(&format!("impl ::flatbuffers::Push for {name}"), |w| {
        w.line(&format!("type Output = {name};"));
        w.line("#[inline]");
        w.block(
            "unsafe fn push(&self, dst: &mut [u8], _written_len: usize)",
            |w| {
                w.line(&format!(
                    "unsafe {{ ::flatbuffers::emplace_scalar::<{rust_type}>(dst, self.bits()) }};"
                ));
            },
        );
        gen_push_alignment(w, underlying_bt);
    });
    w.blank();

    // EndianScalar impl - uses .bits() and from_bits_retain
    w.block(
        &format!("impl ::flatbuffers::EndianScalar for {name}"),
        |w| {
            w.line(&format!("type Scalar = {rust_type};"));
            w.line("#[inline]");
            w.block(&format!("fn to_little_endian(self) -> {rust_type}"), |w| {
                w.line("self.bits().to_le()");
            });
            w.line("#[inline]");
            w.line("#[allow(clippy::wrong_self_convention)]");
            w.block(
                &format!("fn from_little_endian(v: {rust_type}) -> Self"),
                |w| {
                    w.line(&format!("let b = {rust_type}::from_le(v);"));
                    w.line("Self::from_bits_retain(b)");
                },
            );
        },
    );
    w.blank();

    // Verifiable impl
    w.block(&format!("impl<'a> ::flatbuffers::Verifiable for {name}"), |w| {
        w.line("#[inline]");
        w.block("fn run_verifier(\n    v: &mut ::flatbuffers::Verifier, pos: usize\n  ) -> Result<(), ::flatbuffers::InvalidFlatbuffer>", |w| {
            w.line(&format!("{rust_type}::run_verifier(v, pos)"));
        });
    });
    w.blank();

    // SimpleToVerifyInSlice marker
    w.line(&format!(
        "impl ::flatbuffers::SimpleToVerifyInSlice for {name} {{}}"
    ));
    Ok(())
}

/// Without this, `Push` takes the alignment that the type has in memory. On
/// some 32-bit targets that is 4 bytes for a 64-bit integer, and the buffers
/// need 8.
fn gen_push_alignment(w: &mut CodeWriter, underlying_type: BaseType) {
    let size = underlying_type.scalar_byte_size();
    if size < 8 {
        return;
    }
    w.line("#[inline]");
    w.block("fn alignment() -> ::flatbuffers::PushAlignment", |w| {
        w.line(&format!("::flatbuffers::PushAlignment::new({size})"));
    });
}

/// Generate a regular (non-bitflags) enum.
fn generate_regular(
    w: &mut CodeWriter,
    enum_def: &ResolvedEnum,
    opts: &CodeGenOptions,
) -> Result<(), CodeGenError> {
    let name = &enum_def.name;
    let vis = type_visibility(enum_def.attributes.as_ref(), opts);
    let is_union = enum_def.is_union;

    let underlying_bt = enum_def.underlying_type.base_type;
    let rust_type = type_map::scalar_rust_type(underlying_bt);

    // Pre-compute all enum values
    let val_values: Vec<i64> = enum_def.values.iter().map(|v| v.value).collect();

    // Deprecated global constants (non-union enums only, matching C++ flatc)
    if !enum_def.values.is_empty() {
        let min_val = *val_values.iter().min().unwrap_or(&0);
        let max_val = *val_values.iter().max().unwrap_or(&0);
        let upper_name = type_map::to_rust_upper_snake_case(name);
        let depr = "#[deprecated(since = \"2.0.0\", note = \"Use associated constants instead. This will no longer be generated in 2021.\")]";
        w.line(depr);
        w.line(&format!(
            "{vis} const ENUM_MIN_{upper_name}: {rust_type} = {min_val};"
        ));
        w.line(depr);
        w.line(&format!(
            "{vis} const ENUM_MAX_{upper_name}: {rust_type} = {max_val};"
        ));
        w.line(depr);
        w.line("#[allow(non_camel_case_types)]");
        let n = enum_def.values.len();
        w.line(&format!(
            "{vis} const ENUM_VALUES_{upper_name}: [{name}; {n}] = ["
        ));
        w.indent();
        for val in &enum_def.values {
            let vname = &val.name;
            let sanitized = type_map::sanitize_union_const_name(vname);
            let esc = type_map::escape_keyword(&sanitized);
            w.line(&format!("{name}::{esc},"));
        }
        w.dedent();
        w.line("];");
        w.blank();
    }

    // Struct definition
    type_map::gen_rust_doc_comment(w, enum_def.documentation.as_ref());
    w.line("#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]");
    w.line("#[repr(transparent)]");
    w.line(&format!("{vis} struct {name}(pub {rust_type});"));

    // Impl block with constants
    w.line("#[allow(non_upper_case_globals)]");
    w.block(&format!("impl {name}"), |w| {
        // Variant constants
        for (i, val) in enum_def.values.iter().enumerate() {
            let vname = &val.name;
            // Sanitize FQN: "MyGame.Example2.Monster" -> "MyGame_Example2_Monster"
            let sanitized = type_map::sanitize_union_const_name(vname);
            let escaped = type_map::escape_keyword(&sanitized);
            let vval = val_values[i];
            type_map::gen_rust_doc_comment(w, val.documentation.as_ref());
            w.line(&format!("pub const {escaped}: Self = Self({vval});"));
        }

        if !enum_def.values.is_empty() {
            w.blank();
            // ENUM_MIN / ENUM_MAX
            let min_val = *val_values.iter().min().unwrap_or(&0);
            let max_val = *val_values.iter().max().unwrap_or(&0);
            w.line(&format!("pub const ENUM_MIN: {rust_type} = {min_val};"));
            w.line(&format!("pub const ENUM_MAX: {rust_type} = {max_val};"));

            // ENUM_VALUES
            let vals: Vec<String> = enum_def
                .values
                .iter()
                .map(|v| {
                    let sanitized = type_map::sanitize_union_const_name(&v.name);
                    let esc = type_map::escape_keyword(&sanitized);
                    format!("Self::{esc}")
                })
                .collect();
            w.line("pub const ENUM_VALUES: &'static [Self] = &[");
            w.indent();
            for val in &vals {
                w.line(&format!("{val},"));
            }
            w.dedent();
            w.line("];");
        }

        // variant_name()
        w.line("/// Returns the variant's name or \"\" if unknown.");
        w.block("pub fn variant_name(self) -> Option<&'static str>", |w| {
            w.block("match self", |w| {
                let mut named = HashSet::new();
                for val in enum_def.values.iter().filter(|val| named.insert(val.value)) {
                    let vname = &val.name;
                    let sanitized = type_map::sanitize_union_const_name(vname);
                    let escaped = type_map::escape_keyword(&sanitized);
                    // Return sanitized name as string
                    w.line(&format!("Self::{escaped} => Some(\"{sanitized}\"),"));
                }
                w.line("_ => None,");
            });
        });
    });

    // Debug impl
    w.block(&format!("impl ::core::fmt::Debug for {name}"), |w| {
        w.block(
            "fn fmt(&self, f: &mut ::core::fmt::Formatter) -> ::core::fmt::Result",
            |w| {
                w.line("if let Some(name) = self.variant_name() {");
                w.indent();
                w.line("f.write_str(name)");
                w.dedent();
                w.line("} else {");
                w.indent();
                w.line("f.write_fmt(format_args!(\"<UNKNOWN {:?}>\", self.0))");
                w.dedent();
                w.line("}");
            },
        );
    });

    if opts.rust_serialize {
        w.blank();
        w.block(&format!("impl ::serde::Serialize for {name}"), |w| {
            w.block(
                "fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>\nwhere S: ::serde::Serializer",
                |w| {
                    w.line("if let Some(name) = self.variant_name() {");
                    w.indent();
                    w.line(&format!("serializer.serialize_unit_variant(\"{name}\", self.0 as u32, name)"));
                    w.dedent();
                    w.line("} else {");
                    w.indent();
                    w.line(&format!("serializer.serialize_{rust_type}(self.0)"));
                    w.dedent();
                    w.line("}");
                },
            );
        });

        w.blank();
        w.block(&format!("impl<'de> ::serde::Deserialize<'de> for {name}"), |w| {
            w.block(
                "fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>\nwhere D: ::serde::Deserializer<'de>",
                |w| {
                    w.line("struct EnumVisitor;");
                    w.block("impl<'de> ::serde::de::Visitor<'de> for EnumVisitor", |w| {
                        w.line(&format!("type Value = {name};"));
                        w.block("fn expecting(&self, formatter: &mut ::core::fmt::Formatter) -> ::core::fmt::Result", |w| {
                            w.line(&format!("formatter.write_str(\"a {name} variant\")"));
                        });
                        w.block("fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>\nwhere E: ::serde::de::Error", |w| {
                            w.line(&format!("for item in {name}::ENUM_VALUES {{"));
                            w.indent();
                            w.line("if let Some(name) = item.variant_name() {");
                            w.indent();
                            w.line("if name == value { return Ok(*item); }");
                            w.dedent();
                            w.line("}");
                            w.dedent();
                            w.line("}");
                            w.line("Err(E::custom(format!(\"unknown variant: {}\", value)))");
                        });
                        w.block(&format!("fn visit_{rust_type}<E>(self, value: {rust_type}) -> Result<Self::Value, E>\nwhere E: ::serde::de::Error"), |w| {
                            w.line(&format!("Ok({name}(value))"));
                        });
                        // Formats hand over i64 or u64; the enum's own type is
                        // covered above.
                        for wide in ["i64", "u64"].into_iter().filter(|wide| *wide != rust_type) {
                            w.block(&format!("fn visit_{wide}<E>(self, value: {wide}) -> Result<Self::Value, E>\nwhere E: ::serde::de::Error"), |w| {
                                w.line(&format!("Ok({name}(value as {rust_type}))"));
                            });
                        }
                    });
                    w.line("deserializer.deserialize_any(EnumVisitor)");
                },
            );
        });
    }

    // Follow impl
    w.block(
        &format!("impl<'a> ::flatbuffers::Follow<'a> for {name}"),
        |w| {
            w.line("type Inner = Self;");
            w.line("#[inline]");
            w.block(
                "unsafe fn follow(buf: &'a [u8], loc: usize) -> Self::Inner",
                |w| {
                    w.line(&format!(
                        "let b = unsafe {{ ::flatbuffers::read_scalar_at::<{rust_type}>(buf, loc) }};"
                    ));
                    w.line("Self(b)");
                },
            );
        },
    );

    w.blank();
    // Push impl
    w.block(&format!("impl ::flatbuffers::Push for {name}"), |w| {
        w.line(&format!("type Output = {name};"));
        w.line("#[inline]");
        w.block(
            "unsafe fn push(&self, dst: &mut [u8], _written_len: usize)",
            |w| {
                w.line(&format!(
                    "unsafe {{ ::flatbuffers::emplace_scalar::<{rust_type}>(dst, self.0) }};"
                ));
            },
        );
        gen_push_alignment(w, underlying_bt);
    });
    w.blank();

    // EndianScalar impl
    w.block(
        &format!("impl ::flatbuffers::EndianScalar for {name}"),
        |w| {
            w.line(&format!("type Scalar = {rust_type};"));
            w.line("#[inline]");
            w.block(&format!("fn to_little_endian(self) -> {rust_type}"), |w| {
                w.line("self.0.to_le()");
            });
            w.line("#[inline]");
            w.line("#[allow(clippy::wrong_self_convention)]");
            w.block(
                &format!("fn from_little_endian(v: {rust_type}) -> Self"),
                |w| {
                    w.line(&format!("let b = {rust_type}::from_le(v);"));
                    w.line("Self(b)");
                },
            );
        },
    );
    w.blank();

    // Verifiable impl
    w.block(&format!("impl<'a> ::flatbuffers::Verifiable for {name}"), |w| {
        w.line("#[inline]");
        w.block("fn run_verifier(\n    v: &mut ::flatbuffers::Verifier, pos: usize\n  ) -> Result<(), ::flatbuffers::InvalidFlatbuffer>", |w| {
            w.line(&format!("{rust_type}::run_verifier(v, pos)"));
        });
    });
    w.blank();

    // SimpleToVerifyInSlice marker
    w.line(&format!(
        "impl ::flatbuffers::SimpleToVerifyInSlice for {name} {{}}"
    ));

    // For union types: also generate marker struct for table offset
    if is_union {
        w.blank();
        w.line(&format!("{vis} struct {name}UnionTableOffset {{}}"));
    }
    Ok(())
}

/// Generate the Object API union T enum for a union type.
fn gen_union_object_api(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    index: usize,
    opts: &CodeGenOptions,
) -> Result<(), CodeGenError> {
    let enum_def = &schema.enums[index];
    let name = &enum_def.name;
    let t_name = opts.object_names.of(name);
    let current_ns = enum_def
        .namespace
        .as_ref()
        .and_then(|n| n.namespace.as_deref())
        .unwrap_or("");

    let vis = type_visibility(enum_def.attributes.as_ref(), opts);

    // Pre-compute union variant kinds and type indices so no fallible lookup
    // occurs while writing the Object API.
    let variant_info: Vec<Option<(BaseType, usize)>> = enum_def
        .values
        .iter()
        .map(|val| {
            let vname = &val.name;
            if vname == "NONE" {
                return Ok(None);
            }
            let variant_bt = val
                .union_type
                .as_ref()
                .map(|t| t.base_type)
                .unwrap_or(BaseType::BASE_TYPE_NONE);
            match variant_bt {
                BaseType::BASE_TYPE_TABLE | BaseType::BASE_TYPE_STRUCT => {
                    Ok(Some((variant_bt, union_variant_type_index(val)?)))
                }
                _ => Err(CodeGenError::Internal(format!(
                    "union variant '{}::{}' has unsupported Object API type {variant_bt:?}",
                    enum_def.name, val.name
                ))),
            }
        })
        .collect::<Result<Vec<_>, CodeGenError>>()?;

    // Enum definition
    w.line("#[non_exhaustive]");
    let mut derives = vec!["Debug", "Clone", "PartialEq"];
    if opts.rust_serialize {
        derives.push("::serde::Serialize");
        derives.push("::serde::Deserialize");
    }
    w.line(&format!("#[derive({})]", derives.join(", ")));
    w.block(&format!("{vis} enum {t_name}"), |w| {
        w.line("NONE,");
        for (i, val) in enum_def.values.iter().enumerate() {
            let vname = &val.name;
            if vname == "NONE" {
                continue;
            }
            // T enum variants use PascalCase: "MyGame.Example2.Monster" -> "MyGameExample2Monster"
            let t_variant = type_map::escape_keyword(&type_map::fqn_to_pascal(vname));
            if let Some((_, object_idx)) = variant_info[i] {
                let object_name = type_map::resolve_object_name(schema, current_ns, object_idx);
                let object_name = opts.object_names.of(&object_name);
                w.line(&format!("{t_variant}(alloc::boxed::Box<{object_name}>),"));
            }
        }
    });
    w.blank();

    // Default impl
    w.block(&format!("impl Default for {t_name}"), |w| {
        w.block("fn default() -> Self", |w| {
            w.line("Self::NONE");
        });
    });
    w.blank();

    // Type discriminator method
    let snake = type_map::to_rust_snake_case(name);
    w.block(&format!("impl {t_name}"), |w| {
        w.block(&format!("pub fn {snake}_type(&self) -> {name}"), |w| {
            w.block("match self", |w| {
                w.line(&format!("Self::NONE => {name}::NONE,"));
                for val in &enum_def.values {
                    let vname = &val.name;
                    if vname == "NONE" {
                        continue;
                    }
                    // T variant (PascalCase) maps to regular enum constant (underscores)
                    let t_variant = type_map::escape_keyword(&type_map::fqn_to_pascal(vname));
                    let const_name = type_map::escape_keyword(&type_map::sanitize_union_const_name(vname));
                    w.line(&format!("Self::{t_variant}(_) => {name}::{const_name},"));
                }
            });
        });
        w.blank();

        // Pack method
        w.block(
            "pub fn pack<'b, A: ::flatbuffers::Allocator + 'b>(\n    &self,\n    fbb: &mut ::flatbuffers::FlatBufferBuilder<'b, A>,\n  ) -> Option<::flatbuffers::WIPOffset<::flatbuffers::UnionWIPOffset>>",
            |w| {
                w.block("match self", |w| {
                    w.line("Self::NONE => None,");
                    for (i, val) in enum_def.values.iter().enumerate() {
                        let vname = &val.name;
                        if vname == "NONE" {
                            continue;
                        }
                        let t_variant = type_map::escape_keyword(&type_map::fqn_to_pascal(vname));
                        match variant_info[i] {
                            Some((BaseType::BASE_TYPE_TABLE, _)) => {
                                w.line(&format!(
                                    "Self::{t_variant}(v) => Some(v.pack(fbb).as_union_value()),"
                                ));
                            }
                            Some((BaseType::BASE_TYPE_STRUCT, _)) => {
                                w.line(&format!("Self::{t_variant}(v) => {{"));
                                w.indent();
                                w.line("let packed = v.pack();");
                                w.line("Some(fbb.push(&packed).as_union_value())");
                                w.dedent();
                                w.line("},");
                            }
                            _ => unreachable!("validated union variant metadata"),
                        }
                    }
                });
            },
        );

        for (i, val) in enum_def.values.iter().enumerate() {
            let Some((_, object_idx)) = variant_info[i] else {
                continue;
            };
            let object_name = type_map::resolve_object_name(schema, current_ns, object_idx);
            gen_union_variant_accessors(w, &val.name, &opts.object_names.of(&object_name));
        }
    });
    Ok(())
}

/// `take_x`, `as_x` and `as_x_mut` of one variant of a union's Object API type.
fn gen_union_variant_accessors(w: &mut CodeWriter, variant: &str, owned: &str) {
    let t_variant = type_map::escape_keyword(&type_map::fqn_to_pascal(variant));
    let snake = type_map::to_rust_snake_case(&type_map::sanitize_union_const_name(variant));

    w.blank();
    w.line(&format!(
        "/// If the union variant matches, return the owned {owned}, setting the union to NONE."
    ));
    w.block(
        &format!("pub fn take_{snake}(&mut self) -> Option<alloc::boxed::Box<{owned}>>"),
        |w| {
            w.block(&format!("if let Self::{t_variant}(_) = self"), |w| {
                w.line("let v = ::core::mem::replace(self, Self::NONE);");
                w.line(&format!("if let Self::{t_variant}(w) = v {{"));
                w.indent();
                w.line("Some(w)");
                w.dedent();
                w.line("} else {");
                w.indent();
                w.line("unreachable!()");
                w.dedent();
                w.line("}");
                w.dedent();
                w.line("} else {");
                w.indent();
                w.line("None");
            });
        },
    );
    w.line(&format!(
        "/// If the union variant matches, return a reference to the {owned}."
    ));
    w.block(
        &format!("pub fn as_{snake}(&self) -> Option<&{owned}>"),
        |w| {
            w.line(&format!(
                "if let Self::{t_variant}(v) = self {{ Some(v.as_ref()) }} else {{ None }}"
            ));
        },
    );
    w.line(&format!(
        "/// If the union variant matches, return a mutable reference to the {owned}."
    ));
    w.block(
        &format!("pub fn as_{snake}_mut(&mut self) -> Option<&mut {owned}>"),
        |w| {
            w.line(&format!(
                "if let Self::{t_variant}(v) = self {{ Some(v.as_mut()) }} else {{ None }}"
            ));
        },
    );
}
