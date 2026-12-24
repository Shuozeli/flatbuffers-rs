// The public part of the official `flatbuffers/idl.h`, for the library that is
// written in Rust. It has the names and defaults of upstream (Apache-2.0).
//
// What the library does not have is missing here too, so that a program that
// needs it does not compile. This is so for the code generators with their
// options, and for most of what upstream's classes for definitions have.

#ifndef FLATBUFFERS_IDL_H_
#define FLATBUFFERS_IDL_H_

#include <cstddef>
#include <map>
#include <memory>
#include <string>
#include <vector>

#include "flatbuffers/base.h"
#include "flatbuffers/file_manager.h"
#include "flatbuffers/flatbuffers.h"
#include "flatbuffers/flexbuffers.h"
#include "flatbuffers/hash.h"
#include "flatbuffers/reflection.h"

struct FlatcRsParser;

namespace flatbuffers {

// The types of the schema language, with the values of `reflection.fbs`.
enum BaseType {
  BASE_TYPE_NONE = 0,
  BASE_TYPE_UTYPE = 1,
  BASE_TYPE_BOOL = 2,
  BASE_TYPE_CHAR = 3,
  BASE_TYPE_UCHAR = 4,
  BASE_TYPE_SHORT = 5,
  BASE_TYPE_USHORT = 6,
  BASE_TYPE_INT = 7,
  BASE_TYPE_UINT = 8,
  BASE_TYPE_LONG = 9,
  BASE_TYPE_ULONG = 10,
  BASE_TYPE_FLOAT = 11,
  BASE_TYPE_DOUBLE = 12,
  BASE_TYPE_STRING = 13,
  BASE_TYPE_VECTOR = 14,
  BASE_TYPE_STRUCT = 15,
  BASE_TYPE_UNION = 16,
  BASE_TYPE_ARRAY = 17,
  BASE_TYPE_VECTOR64 = 18
};

inline bool IsScalar(BaseType t) {
  return t >= BASE_TYPE_UTYPE && t <= BASE_TYPE_DOUBLE;
}
inline bool IsInteger(BaseType t) {
  return t >= BASE_TYPE_UTYPE && t <= BASE_TYPE_ULONG;
}
inline bool IsFloat(BaseType t) {
  return t == BASE_TYPE_FLOAT || t == BASE_TYPE_DOUBLE;
}

// The keyword of a type, or an empty string.
const char* TypeName(BaseType t);

struct IDLOptions {
  enum class ProtoIdGapAction { NO_OP, WARNING, ERROR };

  // For `GenTextFile`, and for `CodeGenerator::GenerateCode`. Without one, they
  // write files.
  FileSaver* file_saver = nullptr;

  // JSON.
  bool strict_json = false;
  bool output_default_scalars_in_json = false;
  int indent_step = 2;
  bool output_enum_identifiers = true;
  bool skip_unexpected_fields_in_json = false;
  bool allow_non_utf8 = false;
  bool natural_utf8 = false;
  bool protobuf_ascii_alike = false;
  bool size_prefixed = false;
  bool force_defaults = false;
  bool json_nested_legacy_flatbuffers = false;
  bool require_json_eof = true;

  // Schemas.
  bool no_warnings = false;
  bool warnings_as_errors = false;
  bool no_leak_private_annotations = false;
  bool require_explicit_ids = false;
  bool binary_schema_comments = false;
  bool binary_schema_builtins = false;

  // `.proto` files.
  bool proto_mode = false;
  bool proto_oneof_union = false;
  bool include_dependence_headers = true;
  bool keep_prefix = false;
  bool keep_proto_id = false;
  std::string proto_namespace_suffix;
  ProtoIdGapAction proto_id_gap_action = ProtoIdGapAction::WARNING;

  enum Language {
    kJava = 1 << 0,
    kCSharp = 1 << 1,
    kGo = 1 << 2,
    kCpp = 1 << 3,
    kPython = 1 << 5,
    kPhp = 1 << 6,
    kJson = 1 << 7,
    kBinary = 1 << 8,
    kTs = 1 << 9,
    kJsonSchema = 1 << 10,
    kDart = 1 << 11,
    kLua = 1 << 12,
    kLobster = 1 << 13,
    kRust = 1 << 14,
    kKotlin = 1 << 15,
    kSwift = 1 << 16,
    kNim = 1 << 17,
    kProto = 1 << 18,
    kKotlinKmp = 1 << 19,
    kMAX
  };

  // The languages that a schema has to be fine for.
  unsigned long lang_to_generate = 0;
};

// Definitions by name, and in the order of the schema.
template <typename T>
class SymbolTable {
 public:
  T* Lookup(const std::string& name) const {
    auto it = dict.find(name);
    return it == dict.end() ? nullptr : it->second.get();
  }

  std::vector<T*> vec;

 private:
  friend class Parser;

  T* Add(const std::string& key, const std::string& name) {
    auto& entry = dict[key];
    entry.reset(new T());
    entry->name = name;
    vec.push_back(entry.get());
    return entry.get();
  }

  std::map<std::string, std::unique_ptr<T>> dict;
};

struct StructDef;
struct EnumDef;

struct Type {
  BaseType base_type = BASE_TYPE_NONE;
  // Only for vectors and arrays.
  BaseType element = BASE_TYPE_NONE;
  // Set if the type, or the one of the elements, is a table or struct.
  StructDef* struct_def = nullptr;
  // Set if the type, or the one of the elements, is an enum or union.
  EnumDef* enum_def = nullptr;
  uint16_t fixed_length = 0;
};

struct Value {
  Type type;
};

struct FieldDef {
  std::string name;
  Value value;
  bool deprecated = false;
  bool required = false;
  bool optional = false;

  bool IsRequired() const { return required; }
  bool IsOptional() const { return optional; }
  bool IsDefault() const { return !required && !optional; }
};

struct StructDef {
  // Without the namespace.
  std::string name;
  // Whether this is a struct, not a table.
  bool fixed = false;
  SymbolTable<FieldDef> fields;
};

struct EnumDef {
  // Without the namespace.
  std::string name;
  bool is_union = false;
};

class Parser {
 public:
  explicit Parser(const IDLOptions& options = IDLOptions());

  Parser(const Parser&) = delete;
  Parser& operator=(const Parser&) = delete;
  Parser(Parser&&) = default;
  Parser& operator=(Parser&&) = default;

  // Read declarations, which are added to those from before, a JSON object that
  // is written to `builder_`, or both. `include_paths` ends with a nullptr.
  bool Parse(const char* source, const char** include_paths = nullptr,
             const char* source_filename = nullptr);

  bool ParseJson(const char* json, const char* json_filename = nullptr);

  bool ParseFlexBuffer(const char* source, const char* source_filename,
                       flexbuffers::Builder* builder);

  // How many bytes the last call of `Parse` or `ParseJson` used.
  std::ptrdiff_t BytesConsumed() const { return consumed_; }

  // Write the binary schema to `builder_`.
  void Serialize();

  // Read a binary schema. No declarations can be added to it.
  bool Deserialize(const uint8_t* buf, size_t size);
  bool Deserialize(const reflection::Schema* schema) = delete;

  // An empty string if data with the schema `base` can be read with this one.
  std::string ConformTo(const Parser& base);

  // Find a table or struct by its name with the namespace.
  StructDef* LookupStruct(const std::string& id) const {
    return structs_.Lookup(id);
  }

  static bool SupportsOptionalScalars(const IDLOptions& opts);

  // For the functions of the library.
  const FlatcRsParser* impl() const { return impl_.get(); }

 private:
  struct Free {
    void operator()(FlatcRsParser* parser) const;
  };

  // Knows whether the user called `ForceDefaults`.
  class Builder : public FlatBufferBuilder {
   public:
    bool forces_defaults() const { return force_defaults_; }
  };

  bool Finish(bool ok, const std::vector<uint8_t>& buffer, size_t consumed);
  void UpdateDefinitions();

  std::unique_ptr<FlatcRsParser, Free> impl_;
  std::ptrdiff_t consumed_ = 0;

 public:
  // By their names with the namespace.
  SymbolTable<StructDef> structs_;
  SymbolTable<EnumDef> enums_;
  Builder builder_;
  // A nullptr without a `root_type`.
  StructDef* root_struct_def_ = nullptr;
  // Warnings, and what went wrong.
  std::string error_;
  IDLOptions opts;
};

// Write the JSON for a buffer with the root type to `text`. Returns nullptr, or
// what went wrong. That is valid until the next call in this thread.
const char* GenText(const Parser& parser, const void* flatbuffer,
                    std::string* text);
const char* GenTextFromTable(const Parser& parser, const void* table,
                             const std::string& tablename, std::string* text);
// Write the JSON for `builder_` to a file with the extension `.json`.
const char* GenTextFile(const Parser& parser, const std::string& path,
                        const std::string& file_name);

}  // namespace flatbuffers

#endif  // FLATBUFFERS_IDL_H_
