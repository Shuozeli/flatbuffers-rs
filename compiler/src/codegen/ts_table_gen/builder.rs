use crate::schema::resolved::{ResolvedField, ResolvedObject, ResolvedSchema};
use crate::schema::BaseType;

use crate::codegen::code_writer::CodeWriter;
use crate::codegen::ts_names;
use crate::codegen::ts_type_map;
use crate::codegen::type_map;
use crate::codegen::{field_id, field_type_index, obj_byte_size};

use super::helpers;

pub(super) fn gen_start_method(w: &mut CodeWriter, obj: &ResolvedObject) {
    let method = &obj.name;
    let field_count = obj.fields.len();
    w.block(
        &format!("static start{method}(builder:flatbuffers.Builder)"),
        |w| {
            w.line(&format!("builder.startObject({field_count});"));
        },
    );
}

pub(super) fn gen_add_method(w: &mut CodeWriter, schema: &ResolvedSchema, field: &ResolvedField) {
    let fname = ts_type_map::escape_ts_keyword(&ts_type_map::to_camel_case(&field.name));
    let pascal = ts_type_map::escape_ts_keyword(&ts_type_map::to_pascal_case(&field.name));
    let bt = field.type_.base_type;
    let slot = field_id(field).unwrap();

    match bt {
        bt if type_map::is_scalar(bt) => {
            let add_method = ts_type_map::builder_add_field_method(bt);
            let is_optional = field.is_optional;

            // Use enum type name if this is an enum field
            let param_type = helpers::scalar_field_ts_type(schema, field, bt);

            // The runtime only compares the default with the value. Old versions
            // of its declarations do not accept `undefined`.
            let default_val = if is_optional {
                "null".to_string()
            } else {
                helpers::scalar_default_value(field, bt, schema)
            };

            if bt == BaseType::BASE_TYPE_BOOL {
                let default_expr = if is_optional {
                    "null".to_string()
                } else {
                    format!("+{default_val}")
                };
                w.block(
                    &format!(
                        "static add{pascal}(builder:flatbuffers.Builder, {fname}:{param_type})"
                    ),
                    |w| {
                        w.line(&format!(
                            "builder.{add_method}({slot}, +{fname}, {default_expr});"
                        ));
                    },
                );
            } else {
                w.block(
                    &format!(
                        "static add{pascal}(builder:flatbuffers.Builder, {fname}:{param_type})"
                    ),
                    |w| {
                        w.line(&format!(
                            "builder.{add_method}({slot}, {fname}, {default_val});"
                        ));
                    },
                );
            }
        }
        BaseType::BASE_TYPE_STRING | BaseType::BASE_TYPE_TABLE | BaseType::BASE_TYPE_VECTOR => {
            w.block(
                &format!(
                    "static add{pascal}(builder:flatbuffers.Builder, {fname}Offset:flatbuffers.Offset)"
                ),
                |w| {
                    w.line(&format!(
                        "builder.addFieldOffset({slot}, {fname}Offset, 0);"
                    ));
                },
            );
        }
        BaseType::BASE_TYPE_STRUCT => {
            w.block(
                &format!(
                    "static add{pascal}(builder:flatbuffers.Builder, {fname}Offset:flatbuffers.Offset)"
                ),
                |w| {
                    w.line(&format!(
                        "builder.addFieldStruct({slot}, {fname}Offset, 0);"
                    ));
                },
            );
        }
        BaseType::BASE_TYPE_UNION => {
            w.block(
                &format!(
                    "static add{pascal}(builder:flatbuffers.Builder, {fname}Offset:flatbuffers.Offset)"
                ),
                |w| {
                    w.line(&format!(
                        "builder.addFieldOffset({slot}, {fname}Offset, 0);"
                    ));
                },
            );
        }
        _ => {}
    }
}

pub(super) fn gen_vector_helpers(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    field: &ResolvedField,
) {
    let pascal = ts_type_map::escape_ts_keyword(&ts_type_map::to_pascal_case(&field.name));
    let et = field.type_.element_type_or_none();

    if type_map::is_scalar(et) {
        // createXxxVector for scalar types
        let elem_size = et.scalar_byte_size();
        let add_method = ts_type_map::builder_add_method(et);
        let ts_type = helpers::scalar_field_ts_type(schema, field, et);
        let array_name = ts_type_map::typed_array_name(et);

        w.block(
            &format!(
                "static create{pascal}Vector(builder:flatbuffers.Builder, data:{ts_type}[]|{array_name}):flatbuffers.Offset"
            ),
            |w| {
                w.line(&format!(
                    "builder.startVector({elem_size}, data.length, {elem_size});"
                ));
                w.block(
                    "for (let i = data.length - 1; i >= 0; i--)",
                    |w| {
                        let sign = if et == BaseType::BASE_TYPE_BOOL { "+" } else { "" };
                        w.line(&format!("builder.{add_method}({sign}data[i]!);"));
                    },
                );
                w.line("return builder.endVector();");
            },
        );
        w.blank();
    } else if matches!(
        et,
        BaseType::BASE_TYPE_STRING | BaseType::BASE_TYPE_TABLE | BaseType::BASE_TYPE_UNION
    ) {
        // createXxxVector for offset vectors (strings, tables, union values),
        // as upstream flatc. A union value offset of 0 is a NONE element and is
        // stored as a literal 0 rather than as a relative offset.
        w.block(
            &format!(
                "static create{pascal}Vector(builder:flatbuffers.Builder, data:flatbuffers.Offset[]):flatbuffers.Offset"
            ),
            |w| {
                w.line("builder.startVector(4, data.length, 4);");
                w.block("for (let i = data.length - 1; i >= 0; i--)", |w| {
                    if et == BaseType::BASE_TYPE_UNION {
                        w.line("const offset = data[i]!;");
                        w.line("if (offset === 0) builder.addInt32(0); else builder.addOffset(offset);");
                    } else {
                        w.line("builder.addOffset(data[i]!);");
                    }
                });
                w.line("return builder.endVector();");
            },
        );
        w.blank();
    }

    // startXxxVector for all vector types
    let (elem_size, alignment) = match et {
        et if type_map::is_scalar(et) => {
            let s = et.scalar_byte_size();
            (s, s)
        }
        BaseType::BASE_TYPE_STRING | BaseType::BASE_TYPE_TABLE => (4, 4),
        BaseType::BASE_TYPE_STRUCT => {
            let idx = field_type_index(field).unwrap();
            let struct_size = obj_byte_size(&schema.objects[idx]).unwrap();
            let struct_align = schema.objects[idx].min_align.unwrap_or(1) as usize;
            (struct_size, struct_align)
        }
        _ => (4, 4),
    };

    w.block(
        &format!("static start{pascal}Vector(builder:flatbuffers.Builder, numElems:number)"),
        |w| {
            w.line(&format!(
                "builder.startVector({elem_size}, numElems, {alignment});"
            ));
        },
    );
}

pub(super) fn gen_end_method(w: &mut CodeWriter, obj: &ResolvedObject) {
    let method = &obj.name;
    w.block(
        &format!("static end{method}(builder:flatbuffers.Builder):flatbuffers.Offset"),
        |w| {
            w.line("const offset = builder.endObject();");
            // Add required field checks
            for field in &obj.fields {
                if field.is_required {
                    let slot = field_id(field).unwrap();
                    let vt_offset = 4 + 2 * slot;
                    let fname = &field.name;
                    w.line(&format!(
                        "builder.requiredField(offset, {vt_offset}); // {fname}"
                    ));
                }
            }
            w.line("return offset;");
        },
    );
}

pub(super) fn gen_create_fn(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    obj: &ResolvedObject,
    name: &str,
) {
    let method = &obj.name;
    let null = ts_names::missing();
    // Build parameter list (skip deprecated fields)
    let params: Vec<String> = obj
        .fields
        .iter()
        .filter(|f| !f.is_deprecated)
        .map(|f| {
            let fname = ts_type_map::escape_ts_keyword(&ts_type_map::to_camel_case(&f.name));
            let bt = f.type_.base_type;
            let is_optional = f.is_optional;
            let param_type = helpers::create_fn_param_type(schema, f, bt);
            if is_optional && type_map::is_scalar(bt) {
                format!("{fname}:{param_type}|{null}")
            } else {
                format!("{fname}:{param_type}")
            }
        })
        .collect();

    if params.is_empty() {
        w.block(
            &format!("static create{method}(builder:flatbuffers.Builder):flatbuffers.Offset"),
            |w| {
                w.line(&format!("{name}.start{method}(builder);"));
                w.line(&format!("return {name}.end{method}(builder);"));
            },
        );
        return;
    }

    w.block(
        &format!(
            "static create{method}(builder:flatbuffers.Builder, {}):flatbuffers.Offset",
            params.join(", ")
        ),
        |w| {
            w.line(&format!("{name}.start{method}(builder);"));
            for field in &obj.fields {
                if field.is_deprecated {
                    continue;
                }
                let fname =
                    ts_type_map::escape_ts_keyword(&ts_type_map::to_camel_case(&field.name));
                let pascal =
                    ts_type_map::escape_ts_keyword(&ts_type_map::to_pascal_case(&field.name));
                let bt = field.type_.base_type;
                let is_optional = field.is_optional;

                match bt {
                    bt if type_map::is_scalar(bt) => {
                        if is_optional {
                            // Optional scalars: only add if there is a value
                            w.line(&format!("if ({fname} !== {null})"));
                            w.indent();
                            w.line(&format!("{name}.add{pascal}(builder, {fname});"));
                            w.dedent();
                        } else {
                            w.line(&format!("{name}.add{pascal}(builder, {fname});"));
                        }
                    }
                    BaseType::BASE_TYPE_STRING
                    | BaseType::BASE_TYPE_TABLE
                    | BaseType::BASE_TYPE_VECTOR
                    | BaseType::BASE_TYPE_STRUCT
                    | BaseType::BASE_TYPE_UNION => {
                        w.line(&format!("{name}.add{pascal}(builder, {fname});"));
                    }
                    _ => {}
                }
            }
            w.line(&format!("return {name}.end{method}(builder);"));
        },
    );
}
