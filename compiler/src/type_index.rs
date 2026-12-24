use std::collections::HashMap;

use flatc_rs_schema as schema;

use crate::error::{AnalyzeError, Result};

/// Reference to a user-defined type in the schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeRef {
    /// Index into `schema.objects`.
    Object(usize),
    /// Index into `schema.enums`.
    Enum(usize),
}

/// Symbol table mapping fully-qualified type names to schema indices.
#[derive(Debug)]
pub struct TypeIndex {
    /// Maps fully-qualified name (e.g. "MyGame.Sample.Monster") -> TypeRef.
    /// This is the authoritative mapping; duplicate FQNs are an error.
    fqn_types: HashMap<String, TypeRef>,
    /// Maps short name (e.g. "Monster") -> TypeRef.
    /// Short name collisions across namespaces are allowed; they become
    /// ambiguous and require FQN or namespace-qualified resolution.
    short_types: HashMap<String, Option<TypeRef>>,
}

impl TypeIndex {
    /// Build the type index from a parsed schema.
    ///
    /// Each object and enum is registered under its fully-qualified name
    /// (namespace.name). Short names are also indexed but marked ambiguous
    /// if multiple types share the same short name.
    pub fn build(schema: &schema::Schema) -> Result<Self> {
        let mut fqn_types = HashMap::new();
        let mut short_types: HashMap<String, Option<TypeRef>> = HashMap::new();

        for (i, obj) in schema.objects.iter().enumerate() {
            let name = obj.name.as_deref().unwrap_or("");
            let fqn = fully_qualified_name(obj.namespace.as_ref(), name);
            if fqn_types.contains_key(&fqn) {
                return Err(AnalyzeError::DuplicateName {
                    name: fqn,
                    span: obj.span.clone(),
                });
            }
            let type_ref = TypeRef::Object(i);
            fqn_types.insert(fqn, type_ref);
            // Register short name; mark ambiguous on collision
            short_types
                .entry(name.to_string())
                .and_modify(|existing| {
                    // A different type already registered this short name -> ambiguous
                    if *existing != Some(type_ref) {
                        *existing = None;
                    }
                })
                .or_insert(Some(type_ref));
        }

        for (i, enum_decl) in schema.enums.iter().enumerate() {
            let name = enum_decl.name.as_deref().unwrap_or("");
            let fqn = fully_qualified_name(enum_decl.namespace.as_ref(), name);
            if fqn_types.contains_key(&fqn) {
                return Err(AnalyzeError::DuplicateName {
                    name: fqn,
                    span: enum_decl.span.clone(),
                });
            }
            let type_ref = TypeRef::Enum(i);
            fqn_types.insert(fqn, type_ref);
            short_types
                .entry(name.to_string())
                .and_modify(|existing| {
                    if *existing != Some(type_ref) {
                        *existing = None;
                    }
                })
                .or_insert(Some(type_ref));
        }

        Ok(Self {
            fqn_types,
            short_types,
        })
    }

    /// Resolve a type name, trying in order:
    /// 1. The current namespace and its parents, from the innermost to the
    ///    global one: for `Name` in `A.B`, `A.B.Name`, `A.Name`, and `Name`
    /// 2. Short name match (only if unambiguous)
    pub fn resolve(&self, name: &str, current_namespace: Option<&str>) -> Option<TypeRef> {
        self.resolve_in_scope(name, current_namespace, |_| true)
            .or_else(|| self.short_types.get(name).copied().flatten())
    }

    /// Like [`Self::resolve`] for a field of the object with the index `user`.
    ///
    /// Like upstream, a table or struct that is already declared wins over one
    /// of a more specific namespace that is declared later.
    pub fn resolve_for_object(
        &self,
        name: &str,
        current_namespace: Option<&str>,
        user: usize,
    ) -> Option<TypeRef> {
        self.resolve_declared(name, current_namespace, user)
            .or_else(|| self.resolve(name, current_namespace))
    }

    /// The type that `name` refers to if only the objects up to the index
    /// `user` are declared.
    pub fn resolve_declared(
        &self,
        name: &str,
        current_namespace: Option<&str>,
        user: usize,
    ) -> Option<TypeRef> {
        self.resolve_in_scope(name, current_namespace, |type_ref| match type_ref {
            TypeRef::Object(index) => index <= user,
            TypeRef::Enum(_) => true,
        })
    }

    fn resolve_in_scope(
        &self,
        name: &str,
        current_namespace: Option<&str>,
        is_visible: impl Fn(TypeRef) -> bool,
    ) -> Option<TypeRef> {
        let lookup = |name: &str| {
            let found = self.fqn_types.get(name).copied();
            found.filter(|type_ref| is_visible(*type_ref))
        };
        let mut scope = current_namespace.filter(|ns| !ns.is_empty());
        let mut qualified = String::with_capacity(scope.map_or(0, str::len) + 1 + name.len());
        while let Some(ns) = scope {
            qualified.clear();
            qualified.extend([ns, ".", name]);
            if let Some(type_ref) = lookup(&qualified) {
                return Some(type_ref);
            }
            scope = ns.rfind('.').map(|dot| &ns[..dot]);
        }
        lookup(name)
    }
}

/// Build a fully-qualified name from an optional namespace and a short name.
fn fully_qualified_name(ns: Option<&schema::Namespace>, name: &str) -> String {
    match ns.and_then(|n| n.namespace.as_deref()) {
        Some(ns) if !ns.is_empty() => format!("{ns}.{name}"),
        _ => name.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn make_namespace(ns: &str) -> Option<schema::Namespace> {
        let mut n = schema::Namespace::default();
        n.namespace = Some(ns.to_string());
        Some(n)
    }

    #[test]
    fn test_build_and_resolve_simple() {
        let mut schema = schema::Schema::default();

        let mut obj = schema::Object::default();
        obj.name = Some("Monster".into());
        schema.objects.push(obj);

        let mut enum_decl = schema::Enum::default();
        enum_decl.name = Some("Color".into());
        schema.enums.push(enum_decl);

        let index = TypeIndex::build(&schema).unwrap();
        assert_eq!(index.resolve("Monster", None), Some(TypeRef::Object(0)));
        assert_eq!(index.resolve("Color", None), Some(TypeRef::Enum(0)));
        assert_eq!(index.resolve("Unknown", None), None);
    }

    #[test]
    fn test_resolve_with_namespace() {
        let mut schema = schema::Schema::default();

        let mut obj = schema::Object::default();
        obj.name = Some("Monster".into());
        obj.namespace = make_namespace("MyGame.Sample");
        schema.objects.push(obj);

        let index = TypeIndex::build(&schema).unwrap();

        // FQN lookup
        assert_eq!(
            index.resolve("MyGame.Sample.Monster", None),
            Some(TypeRef::Object(0))
        );
        // Short name lookup
        assert_eq!(index.resolve("Monster", None), Some(TypeRef::Object(0)));
        // Namespace-qualified lookup
        assert_eq!(
            index.resolve("Monster", Some("MyGame.Sample")),
            Some(TypeRef::Object(0))
        );
    }

    #[test]
    fn test_resolve_parent_namespace_walking() {
        let mut schema = schema::Schema::default();

        // Type "Weapon" in namespace "A.B"
        let mut obj = schema::Object::default();
        obj.name = Some("Weapon".into());
        obj.namespace = make_namespace("A.B");
        schema.objects.push(obj);

        let index = TypeIndex::build(&schema).unwrap();

        // From "A.B.C", should find "A.B.Weapon" by walking up
        assert_eq!(
            index.resolve("Weapon", Some("A.B.C")),
            Some(TypeRef::Object(0))
        );
        // From "A.B", should find directly
        assert_eq!(
            index.resolve("Weapon", Some("A.B")),
            Some(TypeRef::Object(0))
        );
        // From "X.Y", should not find via parent walking (different branch)
        // but short name still resolves
        assert_eq!(
            index.resolve("Weapon", Some("X.Y")),
            Some(TypeRef::Object(0))
        );
    }

    fn schema_with_two_monsters() -> schema::Schema {
        let monster = |ns: &str| schema::Object {
            name: Some("Monster".to_string()),
            namespace: make_namespace(ns),
            ..schema::Object::default()
        };
        schema::Schema {
            objects: vec![monster(""), monster("A")],
            ..schema::Schema::default()
        }
    }

    #[test]
    fn a_type_of_the_own_namespace_wins_over_a_global_one() {
        // Arrange
        let index = TypeIndex::build(&schema_with_two_monsters()).unwrap();

        // Act
        let found = index.resolve("Monster", Some("A.B"));

        // Assert
        assert_eq!(found, Some(TypeRef::Object(1)));
    }

    #[test]
    fn a_declared_type_wins_over_one_that_is_declared_later() {
        // Arrange
        let index = TypeIndex::build(&schema_with_two_monsters()).unwrap();

        // Act
        let found = index.resolve_for_object("Monster", Some("A.B"), 0);

        // Assert
        assert_eq!(found, Some(TypeRef::Object(0)));
    }

    #[test]
    fn test_duplicate_name_error() {
        let mut schema = schema::Schema::default();

        let mut obj1 = schema::Object::default();
        obj1.name = Some("Monster".into());
        schema.objects.push(obj1);

        let mut obj2 = schema::Object::default();
        obj2.name = Some("Monster".into());
        schema.objects.push(obj2);

        let result = TypeIndex::build(&schema);
        match result {
            Err(AnalyzeError::DuplicateName { name, .. }) => assert_eq!(name, "Monster"),
            _ => panic!("Expected DuplicateName error, got {:?}", result),
        }
    }
}
