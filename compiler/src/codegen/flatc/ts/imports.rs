//! The import statements of a module, upstream `AddImport`.

use std::collections::BTreeMap;

use super::super::model::{Definition, EnumId, StructId, Type};
use super::Generator;
use crate::codegen::CodeGenError;

/// A type that a module can import.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TypeId {
    Struct(StructId),
    Enum(EnumId),
}

impl TypeId {
    pub fn from_struct_index(index: usize) -> Self {
        Self::Struct(StructId(index))
    }

    pub fn from_enum_index(index: usize) -> Self {
        Self::Enum(EnumId(index))
    }
}

/// The names of `unionToX` and `unionListToX`.
#[derive(Debug, Clone)]
pub(super) struct UnionFunctions {
    pub single: String,
    pub list: String,
}

/// Upstream `ImportDefinition`.
#[derive(Debug, Clone)]
pub(super) struct Import {
    /// The name of the type in this module.
    pub name: String,
    /// The name of its object API class in this module.
    pub object_name: String,
    /// The conversion functions of a union in this module.
    pub union_functions: UnionFunctions,
    statement: String,
    dependency: TypeId,
}

/// What a module imports.
#[derive(Debug)]
pub(super) struct Imports {
    /// The type that the module declares, and its name.
    own_type: TypeId,
    own_name: String,
    /// By the unique name of the type.
    imports: BTreeMap<String, Import>,
}

impl Imports {
    pub fn new(own_type: TypeId, own_name: String) -> Self {
        Self {
            own_type,
            own_name,
            imports: BTreeMap::new(),
        }
    }

    /// Upstream `CheckIfNameClashes`. Upstream forgets the type of the module
    /// itself as long as nothing refers to it.
    fn has_clash(&self, dependency: TypeId, name: &str) -> bool {
        dependency != self.own_type
            && (name == self.own_name || self.imports.values().any(|other| other.name == name))
    }

    /// The statements at the top of the module.
    pub fn statements(&self) -> String {
        if self.imports.is_empty() {
            return String::new();
        }
        let others = self
            .imports
            .values()
            .filter(|import| import.dependency != self.own_type);
        let mut code: String = others
            .map(|import| import.statement.clone() + "\n")
            .collect();
        code.push_str("\n\n");
        code
    }
}

impl Generator<'_> {
    pub(super) fn import_struct(
        &self,
        imports: &mut Imports,
        dependent: &[String],
        ty: &Type,
    ) -> Result<Import, CodeGenError> {
        let id = ty
            .struct_def
            .ok_or_else(|| CodeGenError::Internal("a type without its struct".to_string()))?;
        Ok(self.add_import(imports, dependent, TypeId::Struct(id)))
    }

    pub(super) fn import_enum(
        &self,
        imports: &mut Imports,
        dependent: &[String],
        ty: &Type,
    ) -> Result<Import, CodeGenError> {
        let id = ty
            .enum_def
            .ok_or_else(|| CodeGenError::Internal("a type without its enum".to_string()))?;
        Ok(self.add_import(imports, dependent, TypeId::Enum(id)))
    }

    /// Upstream `AddImport`. `dependent` is the namespace of the module.
    pub(super) fn add_import(
        &self,
        imports: &mut Imports,
        dependent: &[String],
        dependency: TypeId,
    ) -> Import {
        let def: &Definition = match dependency {
            TypeId::Struct(id) => &self.idl.struct_def(id).def,
            TypeId::Enum(id) => &self.idl.enum_def(id).def,
        };
        let unique_name = self.namer.namespaced_type(def);
        if let Some(import) = imports.imports.get(&unique_name) {
            return import.clone();
        }

        let import_name = self.namer.type_(def);
        let clashes = imports.has_clash(dependency, &import_name);
        let name = if clashes {
            unique_name.clone()
        } else {
            import_name.clone()
        };
        let object_name = match (dependency, self.idl.opts.generate_object_based_api, clashes) {
            (TypeId::Struct(_), true, true) => self.namer.namespaced_object_type(def),
            (TypeId::Struct(_), true, false) => self.namer.object_type(def),
            _ => name.clone(),
        };

        let mut symbols = if clashes {
            format!("{import_name} as {name}")
        } else {
            name.clone()
        };
        let exported_functions = self.union_functions(&def.name);
        let union_functions = if clashes {
            self.union_functions(&name)
        } else {
            exported_functions.clone()
        };
        match dependency {
            TypeId::Struct(_) if self.idl.opts.generate_object_based_api => {
                if clashes {
                    let imported = self.namer.object_type(def);
                    emit!(symbols, ", {imported} as {object_name}");
                } else {
                    emit!(symbols, ", {object_name}");
                }
            }
            // Upstream imports the functions by the new name if there is a
            // clash, but the module does not have them.
            TypeId::Enum(id) if self.idl.enum_def(id).is_union => {
                let (exported, local) = (&exported_functions, &union_functions);
                if clashes {
                    emit!(symbols, ", {} as {}", exported.single, local.single);
                    emit!(symbols, ", {} as {}", exported.list, local.list);
                } else {
                    emit!(symbols, ", {}, {}", local.single, local.list);
                }
            }
            _ => {}
        }

        let from = self.namer.directories(dependent);
        let to = self.namer.directories(&def.namespace);
        let import = Import {
            statement: format!(
                "import {{ {symbols} }} from '{}/{}{}';",
                relative_directory(&components(&from), &components(&to)),
                self.namer.file_stem(def),
                self.import_extension()
            ),
            name,
            object_name,
            union_functions,
            dependency,
        };
        imports.imports.insert(unique_name, import.clone());
        import
    }

    pub(super) fn union_functions(&self, name: &str) -> UnionFunctions {
        UnionFunctions {
            single: self.namer.function(&format!("unionTo{name}")),
            list: self.namer.function(&format!("unionListTo{name}")),
        }
    }
}

/// Upstream `PathComponents`.
fn components(path: &str) -> Vec<&str> {
    path.split('/').filter(|part| !part.is_empty()).collect()
}

/// Upstream `RelativeDirectory`.
fn relative_directory(from: &[&str], to: &[&str]) -> String {
    let shared = from.iter().zip(to).take_while(|(a, b)| a == b).count();
    let mut parts = vec![".."; from.len() - shared];
    if parts.is_empty() {
        parts.push(".");
    }
    parts.extend(&to[shared..]);
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::relative_directory;

    #[test]
    fn relative_directories_go_through_the_shared_one() {
        // Arrange
        let cases: [(&[&str], &[&str], &str); 4] = [
            (&[], &[], "."),
            (&["a"], &["a", "b"], "./b"),
            (&["a", "b"], &["a", "c"], "../c"),
            (&["a", "b"], &[], "../.."),
        ];

        for (from, to, expected) in cases {
            // Act
            let path = relative_directory(from, to);

            // Assert
            assert_eq!(path, expected);
        }
    }
}
