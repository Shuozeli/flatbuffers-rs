//! Writes the `.fbs` text. A port of upstream's `idl_gen_fbs.cpp` (Apache-2.0).

use std::collections::HashMap;

use super::model::{BaseType, Declarations, Enumeration, Field, NamespaceId, Table, Type};
use super::parser::field_id;
use super::{ConvertedProto, IdGapAction, ProtoError, ProtoOptions};

/// Write `declarations` as the schema `<stem>.fbs`.
pub(super) fn write(
    declarations: &mut Declarations,
    stem: &str,
    options: &ProtoOptions,
) -> Result<ConvertedProto, ProtoError> {
    escape_namespaces(declarations, &options.namespace_suffix);
    let mut writer = Writer {
        declarations,
        output: format!("// Generated from {stem}.proto\n\n"),
        namespace: None,
    };
    if !options.inline_imports {
        writer.includes(options.keep_prefix);
    }
    for enumeration in &declarations.enums {
        if options.inline_imports || !enumeration.is_imported {
            writer.enumeration(enumeration);
        }
    }
    let mut warnings = Vec::new();
    for &id in &declarations.table_order {
        let table = &declarations.tables[id];
        // Upstream also checks the imported tables.
        let ids = map_ids(table, options.id_gaps, &mut warnings)?;
        if options.inline_imports || !table.is_imported {
            writer.table(
                table,
                &if options.keep_ids {
                    ids
                } else {
                    HashMap::new()
                },
            );
        }
    }
    Ok(ConvertedProto {
        schema: writer.output,
        warnings,
    })
}

/// A namespace made from a message may have the name of its table, so it gets
/// an underscore.
fn escape_namespaces(declarations: &mut Declarations, suffix: &str) {
    for namespace in &mut declarations.namespaces {
        let package = namespace
            .components
            .len()
            .saturating_sub(namespace.from_table);
        for component in &mut namespace.components[package..] {
            component.push('_');
        }
        if !suffix.is_empty() {
            namespace.components.insert(package, suffix.to_string());
        }
    }
}

struct Writer<'a> {
    declarations: &'a Declarations,
    output: String,
    /// The last one that was written.
    namespace: Option<NamespaceId>,
}

impl Writer<'_> {
    fn line(&mut self, text: &str) {
        self.output.push_str(text);
        self.output.push('\n');
    }

    fn includes(&mut self, keep_prefix: bool) {
        let mut any = false;
        for name in self.declarations.files.values() {
            if name.is_empty() {
                continue;
            }
            // Like upstream, cut at the last point, wherever it is.
            let stem = name
                .rsplit_once('.')
                .map_or(name.as_str(), |(stem, _)| stem);
            let file = match stem.rsplit_once('/') {
                Some((_, file)) if !keep_prefix => file,
                _ => stem,
            };
            self.line(&format!("include \"{file}.fbs\";"));
            any = true;
        }
        if any {
            self.line("");
        }
    }

    fn enter_namespace(&mut self, id: NamespaceId) {
        if self.namespace != Some(id) {
            self.namespace = Some(id);
            let name = self.declarations.namespaces[id].components.join(".");
            self.line(&format!("namespace {name};\n"));
        }
    }

    fn comment(&mut self, comment: &[String], indent: &str) {
        for line in comment {
            self.line(&format!("{indent}///{line}"));
        }
    }

    fn enumeration(&mut self, enumeration: &Enumeration) {
        self.enter_namespace(enumeration.namespace);
        self.comment(&enumeration.comment, "");
        let name = &enumeration.name;
        if enumeration.is_union {
            self.line(&format!("union {name} {{"));
        } else {
            self.line(&format!("enum {name} : int {{"));
        }
        for value in &enumeration.values {
            self.comment(&value.comment, "  ");
            match value.ty {
                Some(ty) => self.line(&format!("  {},", self.type_name(ty))),
                None => self.line(&format!("  {} = {},", value.name, value.value)),
            }
        }
        self.line("}\n");
    }

    fn table(&mut self, table: &Table, ids: &HashMap<&str, u16>) {
        self.enter_namespace(table.namespace);
        self.comment(&table.comment, "");
        self.line(&format!("table {} {{", table.name));
        for field in &table.fields {
            if !field.ty.is_vector && field.ty.base == BaseType::UnionType {
                continue;
            }
            self.comment(&field.comment, "  ");
            let mut text = format!("  {}:{}", field.name, self.type_name(field.ty));
            if field.constant != "0" {
                text += &format!(" = {}", field.constant);
            }
            let attributes: Vec<String> = [
                field.required.then(|| "required".to_string()),
                field.key.then(|| "key".to_string()),
                ids.get(field.name.as_str()).map(|id| format!("id: {id}")),
            ]
            .into_iter()
            .flatten()
            .collect();
            if !attributes.is_empty() {
                text += &format!(" ({})", attributes.join(","));
            }
            self.line(&format!("{text};"));
        }
        self.line("}\n");
    }

    fn type_name(&self, ty: Type) -> String {
        let declarations = self.declarations;
        let qualify =
            |namespace: NamespaceId, name| declarations.namespaces[namespace].qualify(name);
        let name = match (ty.table, ty.enumeration) {
            (Some(id), _) => {
                let table = &declarations.tables[id];
                qualify(table.namespace, &table.name)
            }
            (None, Some(id)) => {
                let enumeration = &declarations.enums[id];
                qualify(enumeration.namespace, &enumeration.name)
            }
            (None, None) => ty.base.name().to_string(),
        };
        if ty.is_vector {
            format!("[{name}]")
        } else {
            name
        }
    }
}

/// Upstream's `MapProtoIdsToFieldsId`: number the fields in the order of their
/// proto ids. A union also needs an id for its type field.
fn map_ids<'a>(
    table: &'a Table,
    id_gaps: IdGapAction,
    warnings: &mut Vec<String>,
) -> Result<HashMap<&'a str, u16>, ProtoError> {
    let mut ids = HashMap::new();
    let given = |field: &'a Field| field.id.as_deref().filter(|id| !id.is_empty());
    if !table.fields.iter().any(|field| given(field).is_some()) {
        return Ok(ids);
    }
    check_ids(table, id_gaps, warnings)?;

    let mut fields: Vec<(i32, &Field)> = Vec::new();
    for field in &table.fields {
        let Some(id) = &field.id else {
            let name = &table.name;
            return Err(ProtoError::FieldIds(format!(
                "Fields id in struct {name} is missing"
            )));
        };
        let is_union = id.is_empty() && !field.ty.is_vector && field.ty.base == BaseType::Union;
        let order = if is_union {
            -1
        } else {
            i32::from(field_id(id).unwrap_or(0))
        };
        fields.push((order, field));
    }
    fields.sort_by_key(|(order, _)| *order);
    let mut next = 0_u16;
    for (order, field) in fields {
        if order == -1 {
            next = next.wrapping_add(1);
        }
        ids.insert(field.name.as_str(), next);
        next = next.wrapping_add(1);
    }
    Ok(ids)
}

/// Upstream's `ProtobufIdSanityCheck`.
fn check_ids(
    table: &Table,
    id_gaps: IdGapAction,
    warnings: &mut Vec<String>,
) -> Result<(), ProtoError> {
    let name = &table.name;
    let given = table.fields.iter().filter_map(|field| field.id.as_deref());
    let ids: Option<Vec<u16>> = given.filter(|id| !id.is_empty()).map(field_id).collect();
    let Some(mut ids) = ids else {
        return Err(ProtoError::FieldIds(format!(
            "Field id in struct {name} has a non positive number value"
        )));
    };
    ids.sort_unstable();
    if ids.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(ProtoError::FieldIds(format!(
            "Fields in struct {name} have used an id twice"
        )));
    }
    let is_reserved = |id| table.reserved_ids.iter().any(|range| range.contains(id));
    if ids.iter().any(is_reserved) {
        return Err(ProtoError::FieldIds(format!(
            "Fields in struct {name} use id from reserved ids"
        )));
    }
    let has_gap = ids.windows(2).any(|pair| pair[1] - pair[0] != 1);
    if has_gap && id_gaps != IdGapAction::Ignore {
        let message = format!("Fields in struct {name} have gap between ids");
        if id_gaps == IdGapAction::Fail {
            return Err(ProtoError::FieldIds(message));
        }
        warnings.push(message);
    }
    Ok(())
}
