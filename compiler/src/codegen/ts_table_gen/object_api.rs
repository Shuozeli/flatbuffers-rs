use crate::schema::resolved::{ResolvedField, ResolvedObject, ResolvedSchema};
use crate::schema::BaseType;

use crate::codegen::code_writer::CodeWriter;
use crate::codegen::field_type_index;
use crate::codegen::ts_names::{self, Sym};
use crate::codegen::ts_type_map;
use crate::codegen::type_map;
use crate::codegen::CodeGenError;

use super::helpers;

pub(super) fn gen_unpack(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    obj: &ResolvedObject,
    name: &str,
) {
    let non_deprecated: Vec<_> = obj.fields.iter().filter(|f| !f.is_deprecated).collect();
    let object = ts_names::object_type(name);
    w.block(&format!("unpack():{object}"), |w| {
        w.line(&format!("return new {object}("));
        w.indent();
        for (i, field) in non_deprecated.iter().enumerate() {
            let arg = unpack_field_expr(schema, field);
            let comma = if i < non_deprecated.len() - 1 {
                ","
            } else {
                ""
            };
            w.line(&format!("{arg}{comma}"));
        }
        w.dedent();
        w.line(");");
    });
}

pub(super) fn gen_unpack_to(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    obj: &ResolvedObject,
    name: &str,
) {
    let object = ts_names::object_type(name);
    w.block(&format!("unpackTo(_o:{object}):void"), |w| {
        for field in &obj.fields {
            if field.is_deprecated {
                continue;
            }
            let fname = ts_type_map::escape_ts_keyword(&ts_type_map::to_camel_case(&field.name));
            let expr = unpack_field_expr(schema, field);
            w.line(&format!("_o.{fname} = {expr};"));
        }
    });
}

fn unpack_field_expr(schema: &ResolvedSchema, field: &ResolvedField) -> String {
    let fname = ts_type_map::escape_ts_keyword(&ts_type_map::to_camel_case(&field.name));
    let bt = field.type_.base_type;
    let null = ts_names::missing();
    let accessor = ts_names::list_accessor(&fname);

    match bt {
        BaseType::BASE_TYPE_STRUCT => {
            format!("(this.{fname}() !== {null} ? this.{fname}()!.unpack() : {null})")
        }
        BaseType::BASE_TYPE_TABLE => {
            format!("(this.{fname}() !== {null} ? this.{fname}()!.unpack() : {null})")
        }
        BaseType::BASE_TYPE_STRING => {
            format!("this.{fname}()")
        }
        BaseType::BASE_TYPE_VECTOR => {
            let et = field.type_.element_type_or_none();
            match et {
                et if type_map::is_scalar(et) => {
                    let ts_type = helpers::scalar_field_ts_type(schema, field, et);
                    format!(
                        "this.bb!.createScalarList<{ts_type}>({accessor}, this.{fname}Length())"
                    )
                }
                BaseType::BASE_TYPE_STRING => {
                    format!("this.bb!.createScalarList<string>({accessor}, this.{fname}Length())")
                }
                BaseType::BASE_TYPE_TABLE => {
                    let idx = field_type_index(field).unwrap();
                    let table_name = ts_names::sym(schema, Sym::Obj(idx));
                    let table_t = ts_names::sym(schema, Sym::ObjT(idx));
                    format!(
                        "this.bb!.createObjList<{table_name}, {table_t}>({accessor}, this.{fname}Length())"
                    )
                }
                BaseType::BASE_TYPE_STRUCT => {
                    let idx = field_type_index(field).unwrap();
                    let struct_name = ts_names::sym(schema, Sym::Obj(idx));
                    let struct_t = ts_names::sym(schema, Sym::ObjT(idx));
                    format!(
                        "this.bb!.createObjList<{struct_name}, {struct_t}>({accessor}, this.{fname}Length())"
                    )
                }
                BaseType::BASE_TYPE_UNION => unpack_union_vector_expr(schema, field, &fname),
                _ => format!("this.{fname}()"),
            }
        }
        BaseType::BASE_TYPE_UNION => {
            // Unpack union using unionToXxx helper for proper type dispatch
            let idx = field.type_.index.unwrap_or(-1);
            if idx >= 0 && (idx as usize) < schema.enums.len() {
                let union_to = ts_names::sym(schema, Sym::UnionTo(idx as usize));
                let has_string = helpers::union_object_api_value_types(schema, idx as usize)
                    .iter()
                    .any(|t| t == "string");
                let string_case = if has_string {
                    " if (typeof temp === 'string') { return temp; }"
                } else {
                    ""
                };
                format!(
                    "(() => {{ const temp = {union_to}(this.{fname}Type(), (obj:any) => this.{fname}(obj)); if (temp === {null}) {{ return {null}; }}{string_case} return temp.unpack() }})()"
                )
            } else {
                format!("this.{fname}()")
            }
        }
        _ => format!("this.{fname}()"),
    }
}

fn unpack_union_vector_expr(schema: &ResolvedSchema, field: &ResolvedField, fname: &str) -> String {
    let enum_index = field.type_.index.unwrap() as usize;
    let enum_name = ts_names::sym(schema, Sym::Enum(enum_index));
    let union_list_to = ts_names::sym(schema, Sym::UnionListTo(enum_index));
    let mut value_types = helpers::union_object_api_value_types(schema, enum_index);
    let null = ts_names::missing();
    value_types.push(null.to_string());
    let value_type = value_types.join("|");

    format!(
        "(() => {{ const values:({value_type})[] = []; for (let i = 0; i < this.{fname}Length(); i++) {{ const type = this.{fname}Type(i); if (type === {null} || type === {enum_name}.NONE) {{ values.push({null}); continue; }} const value = {union_list_to}(type, (index:number, obj:any) => this.{fname}(index, obj), i); values.push(value === {null} ? {null} : (typeof value === 'string' ? value : value.unpack())); }} return values; }})()"
    )
}

pub(super) fn gen_object_api_class(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    obj: &ResolvedObject,
    name: &str,
) -> Result<(), CodeGenError> {
    validate_object_api_vectors(obj)?;
    let method = &obj.name;
    let t_name = ts_names::object_type(name);
    let null = ts_names::missing();

    w.block(
        &format!("export class {t_name} implements flatbuffers.IGeneratedObject"),
        |w| {
            // Constructor with all fields + defaults (skip deprecated)
            let ctor_params: Vec<String> = obj
                .fields
                .iter()
                .filter(|f| !f.is_deprecated)
                .map(|f| {
                    let fname = ts_type_map::escape_ts_keyword(&ts_type_map::to_camel_case(&f.name));
                    let (ts_type, default) = helpers::object_api_field_type_and_default(schema, f);
                    format!("public {fname}:{ts_type} = {default}")
                })
                .collect();

            if ctor_params.is_empty() {
                w.line("constructor() {}");
            } else {
                w.line("constructor(");
                w.indent();
                for (i, param) in ctor_params.iter().enumerate() {
                    let comma = if i < ctor_params.len() - 1 { "," } else { "" };
                    w.line(&format!("{param}{comma}"));
                }
                w.dedent();
                w.line(") {}");
            }
            w.blank();

            // pack method
            w.block(
                "pack(builder:flatbuffers.Builder):flatbuffers.Offset",
                |w| {
                    // Pre-create strings and vectors
                    let mut has_union_vector = false;
                    for field in &obj.fields {
                        if field.is_deprecated {
                            continue;
                        }
                        let fname =
                            ts_type_map::escape_ts_keyword(&ts_type_map::to_camel_case(&field.name));
                        let bt = field.type_.base_type;
                        match bt {
                            BaseType::BASE_TYPE_STRING => {
                                w.line(&format!(
                                    "const {fname} = (this.{fname} !== {null} ? builder.createString(this.{fname}!) : 0);"
                                ));
                            }
                            BaseType::BASE_TYPE_VECTOR => {
                                let is_union =
                                    field.type_.element_type == Some(BaseType::BASE_TYPE_UNION);
                                // All union vectors share one scope, so only
                                // the first one can have the plain name.
                                let offsets = if is_union && has_union_vector {
                                    format!("{fname}Offsets")
                                } else {
                                    "offsets".to_string()
                                };
                                has_union_vector |= is_union;
                                gen_pack_vector(w, schema, field, &fname, name, &offsets);
                            }
                            // Tables and union values are serialized before
                            // the parent's startObject: the runtime refuses
                            // nested objects (upstream flatc does the same).
                            BaseType::BASE_TYPE_TABLE => {
                                w.line(&format!(
                                    "const {fname} = (this.{fname} !== {null} ? this.{fname}!.pack(builder) : 0);"
                                ));
                            }
                            BaseType::BASE_TYPE_UNION => {
                                // Old versions of the runtime do not accept
                                // `undefined`.
                                let offset = format!("builder.createObjectOffset(this.{fname})");
                                w.line(&match null {
                                    "null" => format!("const {fname} = {offset};"),
                                    _ => format!(
                                        "const {fname} = (this.{fname} !== {null} ? {offset} : 0);"
                                    ),
                                });
                            }
                            _ => {}
                        }
                    }
                    w.blank();

                    // Start the table
                    w.line(&format!("{name}.start{method}(builder);"));

                    // Add each field
                    for field in &obj.fields {
                        if field.is_deprecated {
                            continue;
                        }
                        let fname =
                            ts_type_map::escape_ts_keyword(&ts_type_map::to_camel_case(&field.name));
                        let pascal =
                            ts_type_map::escape_ts_keyword(&ts_type_map::to_pascal_case(&field.name));
                        let bt = field.type_.base_type;

                        match bt {
                            bt if type_map::is_scalar(bt) => {
                                let is_optional = field.is_optional;
                                if is_optional {
                                    w.line(&format!("if (this.{fname} !== {null})"));
                                    w.indent();
                                    w.line(&format!(
                                        "{name}.add{pascal}(builder, this.{fname});"
                                    ));
                                    w.dedent();
                                } else {
                                    w.line(&format!(
                                        "{name}.add{pascal}(builder, this.{fname});"
                                    ));
                                }
                            }
                            BaseType::BASE_TYPE_STRING
                            | BaseType::BASE_TYPE_VECTOR
                            | BaseType::BASE_TYPE_TABLE
                            | BaseType::BASE_TYPE_UNION => {
                                w.line(&format!("{name}.add{pascal}(builder, {fname});"));
                            }
                            BaseType::BASE_TYPE_STRUCT => {
                                w.line(&format!(
                                    "{name}.add{pascal}(builder, (this.{fname} !== {null} ? this.{fname}!.pack(builder) : 0));"
                                ));
                            }
                            _ => {}
                        }
                    }

                    w.line(&format!("return {name}.end{method}(builder);"));
                },
            );
        },
    );
    Ok(())
}

fn validate_object_api_vectors(obj: &ResolvedObject) -> Result<(), CodeGenError> {
    for field in &obj.fields {
        if field.type_.base_type != BaseType::BASE_TYPE_VECTOR {
            continue;
        }
        let element_type = field.type_.element_type_or_none();
        if !type_map::is_scalar(element_type)
            && !matches!(
                element_type,
                BaseType::BASE_TYPE_STRING
                    | BaseType::BASE_TYPE_TABLE
                    | BaseType::BASE_TYPE_STRUCT
                    | BaseType::BASE_TYPE_UNION
            )
        {
            return Err(CodeGenError::Internal(format!(
                "TypeScript Object API cannot pack vector field '{}.{}' with element type {element_type:?}",
                obj.name, field.name
            )));
        }
    }
    Ok(())
}

fn gen_pack_vector(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    field: &ResolvedField,
    fname: &str,
    table_name: &str,
    offsets: &str,
) {
    let et = field.type_.element_type_or_none();
    let pascal = ts_type_map::escape_ts_keyword(&ts_type_map::to_pascal_case(&field.name));

    match et {
        et if type_map::is_scalar(et) => {
            w.line(&format!(
                "const {fname} = {table_name}.create{pascal}Vector(builder, this.{fname});"
            ));
        }
        BaseType::BASE_TYPE_STRING => {
            // Must create each string first, then create the vector
            w.line(&format!("let {fname}Offset = 0;"));
            w.block(&format!("if (this.{fname})"), |w| {
                w.line("const offsets: flatbuffers.Offset[] = [];");
                w.block(&format!("for (const s of this.{fname})"), |w| {
                    w.line("offsets.push(builder.createString(s));");
                });
                w.line(&format!(
                    "{table_name}.start{pascal}Vector(builder, offsets.length);"
                ));
                w.block("for (let i = offsets.length - 1; i >= 0; i--)", |w| {
                    w.line("builder.addOffset(offsets[i]!);");
                });
                w.line(&format!("{fname}Offset = builder.endVector();"));
            });
            // Reassign fname for later use
            w.line(&format!("const {fname} = {fname}Offset;"));
        }
        BaseType::BASE_TYPE_TABLE => {
            w.line(&format!("let {fname}Offset = 0;"));
            w.block(&format!("if (this.{fname})"), |w| {
                w.line("const offsets: flatbuffers.Offset[] = [];");
                w.block(&format!("for (const item of this.{fname})"), |w| {
                    w.line("offsets.push(item.pack(builder));");
                });
                w.line(&format!(
                    "{table_name}.start{pascal}Vector(builder, offsets.length);"
                ));
                w.block("for (let i = offsets.length - 1; i >= 0; i--)", |w| {
                    w.line("builder.addOffset(offsets[i]!);");
                });
                w.line(&format!("{fname}Offset = builder.endVector();"));
            });
            w.line(&format!("const {fname} = {fname}Offset;"));
        }
        BaseType::BASE_TYPE_STRUCT => {
            // Structs are written inline in vectors (not as offsets)
            w.line(&format!("let {fname}Offset = 0;"));
            w.block(&format!("if (this.{fname})"), |w| {
                w.line(&format!(
                    "{table_name}.start{pascal}Vector(builder, this.{fname}.length);"
                ));
                w.block(
                    &format!("for (let i = this.{fname}.length - 1; i >= 0; i--)"),
                    |w| {
                        w.line(&format!("this.{fname}[i]!.pack(builder);"));
                    },
                );
                w.line(&format!("{fname}Offset = builder.endVector();"));
            });
            w.line(&format!("const {fname} = {fname}Offset;"));
        }
        BaseType::BASE_TYPE_UNION => {
            let enum_index = field.type_.index.unwrap() as usize;
            let enum_name = ts_names::sym(schema, Sym::Enum(enum_index));
            let type_fname = format!("{fname}Type");
            let null = ts_names::missing();
            w.block(
                &format!("if (this.{type_fname}.length !== this.{fname}.length)"),
                |w| {
                    w.line(&format!(
                        "throw new Error('{table_name}.{fname} union type and value vectors must have equal lengths');"
                    ));
                },
            );
            w.line(&format!("const {offsets}: flatbuffers.Offset[] = [];"));
            w.block(&format!("for (let i = 0; i < this.{fname}.length; i++)"), |w| {
                w.line(&format!("const type = this.{type_fname}[i]!;"));
                w.line(&format!("const item = this.{fname}[i];"));
                w.block(&format!("if (type === {enum_name}.NONE)"), |w| {
                    w.block(&format!("if (item !== {null})"), |w| {
                        w.line(&format!(
                            "throw new Error('{table_name}.{fname} requires {null} for a NONE union element');"
                        ));
                    });
                    w.line(&format!("{offsets}.push(0);"));
                    w.line("continue;");
                });
                w.block(&format!("if (item === {null})"), |w| {
                    w.line(&format!(
                        "throw new Error('{table_name}.{fname} requires a value for a non-NONE union element');"
                    ));
                });
                w.line(&format!("{offsets}.push(typeof item === 'string' ? builder.createString(item) : item.pack(builder));"));
            });
            w.line(&format!(
                "{table_name}.start{pascal}Vector(builder, {offsets}.length);"
            ));
            w.block(
                &format!("for (let i = {offsets}.length - 1; i >= 0; i--)"),
                |w| {
                    w.line(&format!("const offset = {offsets}[i]!;"));
                    w.line(
                        "if (offset === 0) builder.addInt32(0); else builder.addOffset(offset);",
                    );
                },
            );
            w.line(&format!("const {fname} = builder.endVector();"));
        }
        _ => unreachable!("vector element type was validated before generation"),
    }
}
