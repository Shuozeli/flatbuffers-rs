// The C interface of the Rust library. `src/lib.rs` and `src/ffi.rs` have the
// same declarations.

#ifndef FLATC_RS_H_
#define FLATC_RS_H_

#include <stddef.h>
#include <stdint.h>

extern "C" {

struct FlatcRsParser;

struct FlatcRsBytes {
  const uint8_t* data;
  size_t size;
};

// Takes a result. The bytes are only valid during the call.
struct FlatcRsSink {
  void* context;
  void (*write)(void* context, FlatcRsBytes bytes);
};

struct FlatcRsOptions {
  FlatcRsBytes proto_namespace_suffix;
  uint64_t lang_to_generate;
  int32_t indent_step;
  int32_t proto_id_gap_action;
  bool strict_json;
  bool output_default_scalars_in_json;
  bool output_enum_identifiers;
  bool natural_utf8;
  bool allow_non_utf8;
  bool skip_unexpected_fields_in_json;
  bool protobuf_ascii_alike;
  bool no_warnings;
  bool warnings_as_errors;
  bool no_leak_private_annotations;
  bool require_json_eof;
  bool require_explicit_ids;
  bool json_nested_legacy_flatbuffers;
  bool force_defaults;
  bool size_prefixed;
  bool proto_mode;
  bool proto_oneof_union;
  bool keep_prefix;
  bool keep_proto_id;
  bool include_dependence_headers;
  bool binary_schema_comments;
  bool binary_schema_builtins;
};

struct FlatcRsParseSinks {
  FlatcRsSink messages;
  FlatcRsSink buffer;
  size_t* length;
};

struct FlatcRsField {
  FlatcRsBytes name;
  uint8_t base_type;
  uint8_t element;
  uint16_t fixed_length;
  // Indices in the order of the calls, or -1.
  int32_t object;
  int32_t enumeration;
  bool is_deprecated;
  bool is_required;
  bool is_optional;
};

// All enums and objects come before the first field.
struct FlatcRsDefinitionVisitor {
  void* context;
  void (*enumeration)(void* context, FlatcRsBytes name, FlatcRsBytes full_name,
                      bool is_union);
  void (*object)(void* context, FlatcRsBytes name, FlatcRsBytes full_name,
                 bool is_struct);
  void (*field)(void* context, size_t object, FlatcRsField field);
  void (*root)(void* context, size_t object);
};

struct FlatcRsBuilder {
  void* context;
  uint32_t (*string)(void* context, FlatcRsBytes text);
  uint32_t (*offsets)(void* context, const uint32_t* offsets, size_t count);
  uint32_t (*vector)(void* context, const uint8_t* data, size_t count,
                     size_t size, size_t alignment);
  uint32_t (*structure)(void* context, const uint8_t* data, size_t size,
                        size_t alignment);
  uint32_t (*start_table)(void* context);
  void (*inline_field)(void* context, uint16_t field, const uint8_t* data,
                       size_t size, size_t alignment);
  void (*offset_field)(void* context, uint16_t field, uint32_t offset);
  uint32_t (*end_table)(void* context, uint32_t start);
};

struct FlatcRsFlexBuilder {
  void* context;
  void (*null)(void* context);
  void (*boolean)(void* context, bool value);
  void (*integer)(void* context, int64_t value);
  void (*number)(void* context, double value);
  // There is a zero byte after the text.
  void (*string)(void* context, FlatcRsBytes text);
  void (*key)(void* context, FlatcRsBytes key);
  size_t (*start)(void* context);
  void (*end_vector)(void* context, size_t start);
  // Returns whether all keys are different.
  bool (*end_map)(void* context, size_t start);
};

struct FlatcRsVector {
  size_t position;
  uint32_t length;
  uint32_t element_size;
};

enum FlatcRsPathOperation : int32_t {
  kFlatcRsStripExtension = 0,
  kFlatcRsExtension = 1,
  kFlatcRsFileName = 2,
  kFlatcRsDirectory = 3,
  kFlatcRsJoin = 4,
  kFlatcRsPosix = 5,
  kFlatcRsAbsolute = 6,
  kFlatcRsRelativeToRoot = 7,
  kFlatcRsStripQuotes = 8,
  kFlatcRsStripPrefix = 9
};

FlatcRsParser* flatc_rs_parser_new();
void flatc_rs_parser_free(FlatcRsParser* parser);
bool flatc_rs_parse(FlatcRsParser* parser, FlatcRsBytes text,
                    const char* const* include_paths, const char* file_name,
                    const FlatcRsOptions* options, FlatcRsParseSinks sinks);
bool flatc_rs_parse_json(const FlatcRsParser* parser, FlatcRsBytes text,
                         const FlatcRsOptions* options,
                         FlatcRsParseSinks sinks);
bool flatc_rs_parse_flexbuffer(FlatcRsBytes text,
                               const FlatcRsOptions* options,
                               FlatcRsFlexBuilder builder, FlatcRsSink error);
bool flatc_rs_deserialize(FlatcRsParser* parser, FlatcRsBytes schema,
                          FlatcRsSink error);
bool flatc_rs_serialize(const FlatcRsParser* parser,
                        const FlatcRsOptions* options, FlatcRsSink output,
                        FlatcRsSink error);
void flatc_rs_conform_to(const FlatcRsParser* parser, const FlatcRsParser* base,
                         FlatcRsSink error);
bool flatc_rs_proto_schema(const FlatcRsParser* parser, FlatcRsBytes name,
                           const FlatcRsOptions* options, FlatcRsSink output,
                           FlatcRsSink messages);
void flatc_rs_visit_definitions(const FlatcRsParser* parser,
                                FlatcRsDefinitionVisitor visitor);
bool flatc_rs_support_optional_scalars(uint64_t languages);
bool flatc_rs_table_text(const FlatcRsParser* parser, const uint8_t* table,
                         const FlatcRsBytes* name,
                         const FlatcRsOptions* options, FlatcRsSink output,
                         FlatcRsSink error);

int64_t flatc_rs_get_integer(int8_t base_type, const uint8_t* data);
double flatc_rs_get_float(int8_t base_type, const uint8_t* data);
void flatc_rs_get_text(int8_t base_type, const uint8_t* data,
                       const uint8_t* schema, int32_t index,
                       FlatcRsSink output);
void flatc_rs_set_integer(int8_t base_type, uint8_t* data, int64_t value);
void flatc_rs_set_float(int8_t base_type, uint8_t* data, double value);
void flatc_rs_set_text(int8_t base_type, uint8_t* data, FlatcRsBytes text);
void flatc_rs_visit_fields(const uint8_t* object, bool reverse, void* context,
                           void (*visit)(void* context, const uint8_t* field));
void flatc_rs_set_string(const uint8_t* schema, const uint8_t* root,
                         FlatcRsBytes buffer, size_t string, FlatcRsBytes text,
                         FlatcRsSink output);
size_t flatc_rs_resize_vector(const uint8_t* schema, const uint8_t* root,
                              FlatcRsBytes buffer, FlatcRsVector vector,
                              uint32_t length, FlatcRsSink output);
size_t flatc_rs_add_buffer(FlatcRsBytes buffer, FlatcRsBytes other,
                           FlatcRsSink output);
uint32_t flatc_rs_copy_table(FlatcRsBuilder builder, const uint8_t* schema,
                             const uint8_t* object, const uint8_t* table);
bool flatc_rs_verify(const uint8_t* schema, const uint8_t* root,
                     FlatcRsBytes buffer, size_t start, uint32_t max_depth,
                     uint32_t max_tables);

void flatc_rs_path(FlatcRsPathOperation operation, FlatcRsBytes first,
                   FlatcRsBytes second, FlatcRsSink output);
void flatc_rs_convert_case(FlatcRsBytes name, int32_t output_case,
                           int32_t input_case, FlatcRsSink output);
bool flatc_rs_load_file(FlatcRsBytes path, FlatcRsSink output);
bool flatc_rs_save_file(FlatcRsBytes path, FlatcRsBytes content);
bool flatc_rs_file_exists(FlatcRsBytes path);
bool flatc_rs_is_directory(FlatcRsBytes path);
void flatc_rs_create_directories(FlatcRsBytes path);
bool flatc_rs_environment_variable(FlatcRsBytes name, FlatcRsSink output);

}  // extern "C"

#endif  // FLATC_RS_H_
