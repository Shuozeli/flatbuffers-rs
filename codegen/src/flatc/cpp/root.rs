//! Functions for buffers with the root type of the schema.

use super::super::model::StructDef;
use super::types::{escape, string_literal};
use super::{wrap_name, Generator};

impl Generator<'_> {
    pub(super) fn gen_root_functions(&mut self, def: &StructDef) {
        let idl = self.idl;
        let name = escape(def.name());
        self.code
            .set("CPP_NAME", wrap_name(&def.def.namespace, &name));
        self.code.set("NULLABLE_EXT", self.nullable());
        self.code.set(
            "SIZE_T",
            if self.needs_64_bit_builder {
                ",::flatbuffers::uoffset64_t"
            } else {
                ""
            },
        );
        let has_identifier = !idl.file_identifier.is_empty();
        let identifier = if has_identifier {
            format!("{name}Identifier()")
        } else {
            "nullptr".to_string()
        };
        self.code.set("ID", identifier);
        self.code.set("STRUCT_NAME", name);

        self.code.add(
            "inline const {{CPP_NAME}} *{{NULLABLE_EXT}}Get{{STRUCT_NAME}}(const void *buf) {
  return ::flatbuffers::GetRoot<{{CPP_NAME}}>(buf);
}

inline const {{CPP_NAME}} *{{NULLABLE_EXT}}GetSizePrefixed{{STRUCT_NAME}}(const void *buf) {
  return ::flatbuffers::GetSizePrefixedRoot<{{CPP_NAME}}{{SIZE_T}}>(buf);
}
",
        );
        if self.opts.mutable_buffer {
            self.code.add(
                "inline {{STRUCT_NAME}} *GetMutable{{STRUCT_NAME}}(void *buf) {
  return ::flatbuffers::GetMutableRoot<{{STRUCT_NAME}}>(buf);
}

inline {{CPP_NAME}} *{{NULLABLE_EXT}}GetMutableSizePrefixed{{STRUCT_NAME}}(void *buf) {
  return ::flatbuffers::GetMutableSizePrefixedRoot<{{CPP_NAME}}{{SIZE_T}}>(buf);
}
",
            );
        }
        if has_identifier {
            self.gen_constant_function("Identifier", &idl.file_identifier);
            self.code.add(
                "inline bool {{STRUCT_NAME}}BufferHasIdentifier(const void *buf) {
  return ::flatbuffers::BufferHasIdentifier(
      buf, {{STRUCT_NAME}}Identifier());
}

inline bool SizePrefixed{{STRUCT_NAME}}BufferHasIdentifier(const void *buf) {
  return ::flatbuffers::BufferHasIdentifier(
      buf, {{STRUCT_NAME}}Identifier(), true);
}
",
            );
        }
        self.code.add(
            "template <bool B = false>
inline bool Verify{{STRUCT_NAME}}Buffer(
    ::flatbuffers::VerifierTemplate<B> &verifier) {
  return verifier.template VerifyBuffer<{{CPP_NAME}}>({{ID}});
}

template <bool B = false>
inline bool VerifySizePrefixed{{STRUCT_NAME}}Buffer(
    ::flatbuffers::VerifierTemplate<B> &verifier) {
  return verifier.template VerifySizePrefixedBuffer<{{CPP_NAME}}{{SIZE_T}}>({{ID}});
}
",
        );
        if !idl.file_extension.is_empty() {
            self.gen_constant_function("Extension", &idl.file_extension);
        }
        let argument = if has_identifier {
            ", {{STRUCT_NAME}}Identifier()"
        } else {
            ""
        };
        let builder = self.builder();
        for (function, prefix) in [("Finish", ""), ("FinishSizePrefixed", "SizePrefixed")] {
            self.code.add(format!(
                "inline void Finish{prefix}{{{{STRUCT_NAME}}}}Buffer(
    {builder} &fbb,
    ::flatbuffers::Offset<{{{{CPP_NAME}}}}> root) {{
  fbb.{function}(root{argument});
}}
"
            ));
        }
        if self.opts.generate_object_based_api {
            let native_name = self.wrapped_native_name(def);
            let result = self.native_ptr(&native_name, None, false);
            let constructor = self.native_ptr(&native_name, None, true);
            for prefix in ["", "SizePrefixed"] {
                self.code.add(format!(
                    "inline {result} UnPack{prefix}{{{{STRUCT_NAME}}}}(
    const void *buf,
    const ::flatbuffers::resolver_function_t *res = nullptr) {{
  return {constructor}(Get{prefix}{{{{STRUCT_NAME}}}}(buf)->UnPack(res));
}}
"
                ));
            }
        }
    }

    /// A function that returns a text of the schema.
    fn gen_constant_function(&mut self, suffix: &str, text: &str) {
        self.code.add(format!(
            "inline const char *{{{{STRUCT_NAME}}}}{suffix}() {{
  return {};
}}
",
            string_literal(text)
        ));
    }
}
