//! Upstream's `Namer` and `IdlNamer`: names of generated declarations.

use super::model::{Definition, EnumDef, EnumVal, FieldDef, StructDef};
use super::options::IdlOptions;
use super::text::{convert_case, convert_snake, Case};

/// Whether keywords are escaped before or after the case conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Escape {
    BeforeConvertingCase,
    AfterConvertingCase,
}

/// Upstream `Namer::Config`.
#[derive(Debug, Clone)]
pub(super) struct NamerConfig {
    pub types: Case,
    pub constants: Case,
    pub methods: Case,
    pub functions: Case,
    pub fields: Case,
    pub variables: Case,
    pub variants: Case,
    /// Between the enum and the variant in [`IdlNamer::enum_variant`].
    pub enum_variant_seperator: &'static str,
    pub escape_keywords: Escape,
    pub namespaces: Case,
    pub namespace_seperator: &'static str,
    pub object_prefix: String,
    pub object_suffix: String,
    pub keyword_prefix: &'static str,
    pub keyword_suffix: &'static str,
    pub filenames: Case,
    pub directories: Case,
    pub filename_suffix: String,
    pub filename_extension: String,
}

impl NamerConfig {
    /// Upstream `WithFlagOptions`.
    pub fn with_flag_options(self, opts: &IdlOptions) -> Self {
        Self {
            object_prefix: opts.object_prefix.clone(),
            object_suffix: opts.object_suffix.clone(),
            filename_suffix: opts.filename_suffix.clone(),
            ..self
        }
    }
}

/// Anything with a name that a schema declares.
pub(super) trait Named {
    fn schema_name(&self) -> &str;
}

impl Named for str {
    fn schema_name(&self) -> &str {
        self
    }
}

impl Named for String {
    fn schema_name(&self) -> &str {
        self
    }
}

impl Named for Definition {
    fn schema_name(&self) -> &str {
        &self.name
    }
}

impl Named for StructDef {
    fn schema_name(&self) -> &str {
        &self.def.name
    }
}

impl Named for EnumDef {
    fn schema_name(&self) -> &str {
        &self.def.name
    }
}

impl Named for FieldDef {
    fn schema_name(&self) -> &str {
        &self.def.name
    }
}

impl Named for EnumVal {
    fn schema_name(&self) -> &str {
        &self.name
    }
}

/// Upstream `IdlNamer`. Methods with a prefix or suffix join the parts with
/// `_` before converting the case, unless noted otherwise.
pub(super) struct IdlNamer {
    pub config: NamerConfig,
    keywords: &'static [&'static str],
}

impl IdlNamer {
    pub fn new(config: NamerConfig, keywords: &'static [&'static str]) -> Self {
        Self { config, keywords }
    }

    pub fn escape_keyword(&self, name: &str) -> String {
        if self.keywords.contains(&name) {
            format!(
                "{}{name}{}",
                self.config.keyword_prefix, self.config.keyword_suffix
            )
        } else {
            name.to_string()
        }
    }

    pub fn format(&self, name: &str, case: Case) -> String {
        match self.config.escape_keywords {
            Escape::BeforeConvertingCase => {
                convert_case(&self.escape_keyword(name), case, Case::LowerCamel)
            }
            Escape::AfterConvertingCase => {
                self.escape_keyword(&convert_case(name, case, Case::LowerCamel))
            }
        }
    }

    pub fn method(&self, name: &(impl Named + ?Sized)) -> String {
        self.format(name.schema_name(), self.config.methods)
    }

    pub fn method2(
        &self,
        prefix: &(impl Named + ?Sized),
        suffix: &(impl Named + ?Sized),
    ) -> String {
        let name = format!("{}_{}", prefix.schema_name(), suffix.schema_name());
        self.format(&name, self.config.methods)
    }

    pub fn method3(&self, prefix: &str, name: &(impl Named + ?Sized), suffix: &str) -> String {
        let name = format!("{prefix}_{}_{suffix}", name.schema_name());
        self.format(&name, self.config.methods)
    }

    pub fn constant(&self, name: &(impl Named + ?Sized)) -> String {
        self.format(name.schema_name(), self.config.constants)
    }

    pub fn function(&self, name: &(impl Named + ?Sized)) -> String {
        self.format(name.schema_name(), self.config.functions)
    }

    pub fn variable(&self, name: &(impl Named + ?Sized)) -> String {
        self.format(name.schema_name(), self.config.variables)
    }

    pub fn variable2(&self, prefix: &str, name: &(impl Named + ?Sized)) -> String {
        let name = format!("{prefix}_{}", name.schema_name());
        self.format(&name, self.config.variables)
    }

    pub fn field(&self, name: &(impl Named + ?Sized)) -> String {
        self.format(name.schema_name(), self.config.fields)
    }

    pub fn field2(&self, name: &(impl Named + ?Sized), suffix: &str) -> String {
        let name = format!("{}_{suffix}", name.schema_name());
        self.format(&name, self.config.fields)
    }

    pub fn variant(&self, name: &(impl Named + ?Sized)) -> String {
        self.format(name.schema_name(), self.config.variants)
    }

    pub fn enum_variant(&self, enum_def: &EnumDef, val: &EnumVal) -> String {
        format!(
            "{}{}{}",
            self.type_(enum_def),
            self.config.enum_variant_seperator,
            self.variant(val)
        )
    }

    pub fn type_(&self, name: &(impl Named + ?Sized)) -> String {
        self.format(name.schema_name(), self.config.types)
    }

    pub fn object_type(&self, name: &(impl Named + ?Sized)) -> String {
        format!(
            "{}{}{}",
            self.config.object_prefix,
            self.type_(name),
            self.config.object_suffix
        )
    }

    pub fn namespace_component(&self, name: &str) -> String {
        self.format(name, self.config.namespaces)
    }

    pub fn namespace(&self, components: &[String]) -> String {
        components
            .iter()
            .map(|component| self.namespace_component(component))
            .collect::<Vec<_>>()
            .join(self.config.namespace_seperator)
    }

    fn namespaced(&self, components: &[String], name: &str) -> String {
        let mut out = self.namespace(components);
        if !out.is_empty() {
            out.push_str(self.config.namespace_seperator);
        }
        out + name
    }

    pub fn namespaced_type_name(&self, namespace: &[String], name: &str) -> String {
        self.namespaced(namespace, &self.type_(name))
    }

    pub fn namespaced_type(&self, def: &Definition) -> String {
        self.namespaced(&def.namespace, &self.type_(def))
    }

    pub fn namespaced_object_type(&self, def: &Definition) -> String {
        self.namespaced(&def.namespace, &self.object_type(def))
    }

    pub fn namespaced_enum_variant(&self, enum_def: &EnumDef, val: &EnumVal) -> String {
        self.namespaced(&enum_def.def.namespace, &self.enum_variant(enum_def, val))
    }

    /// File name without suffix and extension.
    pub fn file_stem(&self, name: &(impl Named + ?Sized)) -> String {
        convert_case(name.schema_name(), self.config.filenames, Case::UpperCamel)
    }

    pub fn file(&self, name: &(impl Named + ?Sized)) -> String {
        format!(
            "{}{}{}",
            self.file_stem(name),
            self.config.filename_suffix,
            self.config.filename_extension
        )
    }

    /// The directory of a namespace relative to the output directory, ending
    /// with `/` unless empty.
    pub fn directories(&self, components: &[String]) -> String {
        self.directories_from(components, Case::UpperCamel)
    }

    pub fn directories_from(&self, components: &[String], input_case: Case) -> String {
        components
            .iter()
            .map(|component| convert_case(component, self.config.directories, input_case) + "/")
            .collect()
    }

    /// Upstream `LegacyKotlinMethod`.
    pub fn legacy_kotlin_method(
        &self,
        prefix: &str,
        name: &(impl Named + ?Sized),
        suffix: &str,
    ) -> String {
        let name = convert_snake(&self.escape_keyword(name.schema_name()), Case::UpperCamel);
        format!("{prefix}{name}{suffix}")
    }

    /// Upstream `LegacyRustNativeVariant`.
    pub fn legacy_rust_native_variant(&self, val: &EnumVal) -> String {
        convert_snake(&self.escape_keyword(&val.name), Case::UpperCamel)
    }

    /// Upstream `LegacyRustFieldOffsetName`.
    pub fn legacy_rust_field_offset_name(&self, field: &FieldDef) -> String {
        format!("VT_{}", self.escape_keyword(field.name())).to_ascii_uppercase()
    }

    /// Upstream `LegacyRustUnionTypeOffsetName`.
    pub fn legacy_rust_union_type_offset_name(&self, field: &FieldDef) -> String {
        let name = format!("{}_type", field.name());
        format!("VT_{}", self.escape_keyword(&name)).to_ascii_uppercase()
    }

    /// Upstream `LegacyRustUnionTypeMethod`, which does not escape keywords.
    pub fn legacy_rust_union_type_method(&self, field: &FieldDef) -> String {
        let name = convert_case(field.name(), self.config.fields, Case::LowerCamel);
        format!("{name}_type")
    }
}
