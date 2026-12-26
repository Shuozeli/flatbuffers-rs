//! JSON Schema generator, a port of upstream's `idl_gen_json_schema.cpp`
//! (Apache-2.0).

use super::base::{file, unsupported};
use super::model::{BaseType, Definition, FieldDef, Idl, StructDef, Type};
use crate::codegen::{CodeGenError, GeneratedFile};

pub(super) fn generate(idl: &Idl<'_>) -> Result<Vec<GeneratedFile>, CodeGenError> {
    let root = idl.root().ok_or_else(|| {
        CodeGenError::Unsupported("a JSON schema needs a root_type in the schema".to_string())
    })?;
    let mut definitions = Vec::new();
    for def in &idl.enums {
        let names: Vec<String> = def
            .vals
            .iter()
            .map(|val| format!("\"{}\"", val.name))
            .collect();
        definitions.push(format!(
            "    \"{}\" : {{\n      \"type\" : \"string\",\n      \"enum\": [{}]\n    }}",
            full_name(&def.def),
            names.join(", ")
        ));
    }
    for def in &idl.structs {
        definitions.push(struct_definition(idl, def)?);
    }
    let code = format!(
        "{{\n  \"$schema\": \"https://json-schema.org/draft/2019-09/schema\",\n  \"definitions\": {{\n{}\n  }},\n  \"$ref\" : \"#/definitions/{}\"\n}}\n",
        definitions.join(",\n"),
        full_name(&root.def)
    );
    Ok(vec![file(format!("{}.schema.json", idl.file_name), code)])
}

fn struct_definition(idl: &Idl<'_>, def: &StructDef) -> Result<String, CodeGenError> {
    let mut code = format!(
        "    \"{}\" : {{\n      \"type\" : \"object\",\n",
        full_name(&def.def)
    );
    if let Some(description) = description(&def.def.doc_comment) {
        code.push_str(&format!("      \"description\" : {description},\n"));
    }
    code.push_str("      \"properties\" : {\n");
    for (i, field) in def.fields.iter().enumerate() {
        code.push_str(&property(idl, field)?);
        code.push_str(if i + 1 < def.fields.len() {
            ",\n"
        } else {
            "\n"
        });
    }
    code.push_str("      },\n");
    let required: Vec<String> = def
        .fields
        .iter()
        .filter(|field| field.is_required())
        .map(|field| format!("\"{}\"", field.name()))
        .collect();
    if !required.is_empty() {
        code.push_str(&format!(
            "      \"required\" : [{}],\n",
            required.join(", ")
        ));
    }
    code.push_str("      \"additionalProperties\" : false\n    }");
    Ok(code)
}

fn property(idl: &Idl<'_>, field: &FieldDef) -> Result<String, CodeGenError> {
    let mut parts = vec![type_text(idl, field)?];
    if field.ty.is_array() {
        parts.push(format!("\"minItems\": {}", field.ty.fixed_length));
        parts.push(format!("\"maxItems\": {}", field.ty.fixed_length));
    }
    if field.deprecated {
        parts.push("\"deprecated\" : true".to_string());
    }
    if let Some(description) = description(&field.def.doc_comment) {
        parts.push(format!("\"description\" : {description}"));
    }
    let indent = " ".repeat(16);
    Ok(format!(
        "        \"{}\" : {{\n{indent}{}\n{}}}",
        field.name(),
        parts.join(&format!(",\n{indent}")),
        " ".repeat(14)
    ))
}

fn full_name(def: &Definition) -> String {
    let mut name = def.namespace.join("_");
    if !name.is_empty() {
        name.push('_');
    }
    name + &def.name
}

fn type_ref(def: &Definition) -> String {
    format!("\"$ref\" : \"#/definitions/{}\"", full_name(def))
}

fn type_text(idl: &Idl<'_>, field: &FieldDef) -> Result<String, CodeGenError> {
    let ty = &field.ty;
    match ty.base_type {
        BaseType::Array | BaseType::Vector => Ok(format!(
            "\"type\" : \"array\", \"items\" : {{{}}}",
            single_type(idl, &ty.vector_type())
        )),
        BaseType::Union => {
            let union_def = idl
                .type_enum(ty)
                .ok_or_else(|| unsupported(&field.def, "the union is missing"))?;
            let mut members = Vec::new();
            for val in &union_def.vals {
                match idl.type_struct(&val.union_type) {
                    Some(def) => members.push(format!("{{ {} }}", type_ref(&def.def))),
                    None if val.union_type.base_type == BaseType::None => {}
                    None => return Err(unsupported(&field.def, "union members must be tables")),
                }
            }
            Ok(format!("\"anyOf\": [{}]", members.join(",")))
        }
        _ => Ok(single_type(idl, ty)),
    }
}

fn single_type(idl: &Idl<'_>, ty: &Type) -> String {
    if let Some(def) = idl.type_struct(ty) {
        return type_ref(&def.def);
    }
    if let Some(def) = idl.type_enum(ty) {
        return type_ref(&def.def);
    }
    let integer = |min: &str, max: &str| {
        format!("\"type\" : \"integer\", \"minimum\" : {min}, \"maximum\" : {max}")
    };
    match ty.base_type {
        BaseType::Bool => "\"type\" : \"boolean\"".to_string(),
        BaseType::Char => integer("-128", "127"),
        // The missing space is upstream's.
        BaseType::UChar => "\"type\" : \"integer\", \"minimum\" : 0, \"maximum\" :255".to_string(),
        BaseType::Short => integer("-32768", "32767"),
        BaseType::UShort => integer("0", "65535"),
        BaseType::Int => integer("-2147483648", "2147483647"),
        BaseType::UInt => integer("0", "4294967295"),
        BaseType::Long => integer("-9223372036854775808", "9223372036854775807"),
        BaseType::ULong => integer("0", "18446744073709551615"),
        BaseType::Float | BaseType::Double => "\"type\" : \"number\"".to_string(),
        BaseType::String => "\"type\" : \"string\"".to_string(),
        _ => String::new(),
    }
}

/// A doc comment as a JSON string, if there is any text.
fn description(lines: &[String]) -> Option<String> {
    let is_space = |c: char| matches!(c, ' ' | '\t'..='\r');
    let lines: Vec<&str> = lines
        .iter()
        .map(|line| match line.trim_matches(is_space) {
            "" => line.as_str(),
            trimmed => trimmed,
        })
        .collect();
    let text = lines.join("\n");
    (!text.is_empty()).then(|| escape_string(&text))
}

/// Upstream `EscapeString` with `natural_utf8`.
fn escape_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}
