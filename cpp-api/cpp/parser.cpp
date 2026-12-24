#include "flatbuffers/idl.h"

#include "convert.h"
#include "flatbuffers/util.h"
#include "options.h"

using flatc_rs::Bytes;
using flatc_rs::Options;
using flatc_rs::SinkTo;
using flatc_rs::ToString;

namespace flatc_rs {

FlatcRsOptions Options(const flatbuffers::IDLOptions& options) {
  FlatcRsOptions result;
  result.proto_namespace_suffix = Bytes(options.proto_namespace_suffix);
  result.lang_to_generate = options.lang_to_generate;
  result.indent_step = options.indent_step;
  result.proto_id_gap_action = static_cast<int32_t>(options.proto_id_gap_action);
  result.strict_json = options.strict_json;
  result.output_default_scalars_in_json =
      options.output_default_scalars_in_json;
  result.output_enum_identifiers = options.output_enum_identifiers;
  result.natural_utf8 = options.natural_utf8;
  result.allow_non_utf8 = options.allow_non_utf8;
  result.skip_unexpected_fields_in_json =
      options.skip_unexpected_fields_in_json;
  result.protobuf_ascii_alike = options.protobuf_ascii_alike;
  result.no_warnings = options.no_warnings;
  result.warnings_as_errors = options.warnings_as_errors;
  result.no_leak_private_annotations = options.no_leak_private_annotations;
  result.require_json_eof = options.require_json_eof;
  result.require_explicit_ids = options.require_explicit_ids;
  result.json_nested_legacy_flatbuffers =
      options.json_nested_legacy_flatbuffers;
  result.force_defaults = options.force_defaults;
  result.size_prefixed = options.size_prefixed;
  result.proto_mode = options.proto_mode;
  result.proto_oneof_union = options.proto_oneof_union;
  result.keep_prefix = options.keep_prefix;
  result.keep_proto_id = options.keep_proto_id;
  result.include_dependence_headers = options.include_dependence_headers;
  result.binary_schema_comments = options.binary_schema_comments;
  result.binary_schema_builtins = options.binary_schema_builtins;
  return result;
}

}  // namespace flatc_rs

namespace flatbuffers {

const char* TypeName(BaseType t) {
  static const char* const kNames[] = {
      "",    "",     "bool",  "byte",  "ubyte",  "short",  "ushort",
      "int", "uint", "long",  "ulong", "float",  "double", "string",
      "",    "",     "",      "",      ""};
  return kNames[t];
}

void Parser::Free::operator()(FlatcRsParser* parser) const {
  flatc_rs_parser_free(parser);
}

Parser::Parser(const IDLOptions& options)
    : impl_(flatc_rs_parser_new()), opts(options) {
  builder_.ForceDefaults(opts.force_defaults);
}

bool Parser::Parse(const char* source, const char** include_paths,
                   const char* source_filename) {
  std::vector<uint8_t> buffer;
  size_t consumed = 0;
  auto options = Options(opts);
  options.force_defaults = builder_.forces_defaults();
  const bool ok = flatc_rs_parse(
      impl_.get(), Bytes(source), include_paths, source_filename, &options,
      FlatcRsParseSinks{SinkTo(&error_), SinkTo(&buffer), &consumed});
  UpdateDefinitions();
  return Finish(ok, buffer, consumed);
}

bool Parser::ParseJson(const char* json, const char* json_filename) {
  (void)json_filename;
  std::vector<uint8_t> buffer;
  size_t consumed = 0;
  auto options = Options(opts);
  options.force_defaults = builder_.forces_defaults();
  const bool ok = flatc_rs_parse_json(
      impl_.get(), Bytes(json), &options,
      FlatcRsParseSinks{SinkTo(&error_), SinkTo(&buffer), &consumed});
  return Finish(ok, buffer, consumed);
}

bool Parser::Finish(bool ok, const std::vector<uint8_t>& buffer,
                    size_t consumed) {
  builder_.Clear();
  if (!buffer.empty()) builder_.PushFlatBuffer(buffer.data(), buffer.size());
  consumed_ = static_cast<std::ptrdiff_t>(consumed);
  return ok;
}

namespace {

// Add a value to another FlexBuffer.
void AddValue(flexbuffers::Reference value, flexbuffers::Builder* builder) {
  switch (value.GetType()) {
    case flexbuffers::FBT_NULL:
      builder->Null();
      break;
    case flexbuffers::FBT_BOOL:
      builder->Bool(value.AsBool());
      break;
    case flexbuffers::FBT_INT:
      builder->Int(value.AsInt64());
      break;
    case flexbuffers::FBT_UINT:
      builder->UInt(value.AsUInt64());
      break;
    case flexbuffers::FBT_FLOAT:
      builder->Double(value.AsDouble());
      break;
    case flexbuffers::FBT_STRING: {
      const auto text = value.AsString();
      builder->String(text.c_str(), text.length());
      break;
    }
    case flexbuffers::FBT_MAP: {
      const auto map = value.AsMap();
      const auto keys = map.Keys();
      const auto values = map.Values();
      const auto start = builder->StartMap();
      for (size_t i = 0; i < keys.size(); i++) {
        builder->Key(keys[i].AsKey());
        AddValue(values[i], builder);
      }
      builder->EndMap(start);
      break;
    }
    default: {
      // JSON arrays are vectors, with or without a type for all elements.
      const auto is_typed = value.IsTypedVector();
      const auto start = builder->StartVector();
      if (is_typed) {
        const auto elements = value.AsTypedVector();
        for (size_t i = 0; i < elements.size(); i++) {
          AddValue(elements[i], builder);
        }
      } else {
        const auto elements = value.AsVector();
        for (size_t i = 0; i < elements.size(); i++) {
          AddValue(elements[i], builder);
        }
      }
      builder->EndVector(start, is_typed, false);
      break;
    }
  }
}

}  // namespace

bool Parser::ParseFlexBuffer(const char* source, const char* source_filename,
                             flexbuffers::Builder* builder) {
  (void)source_filename;
  std::vector<uint8_t> buffer;
  const auto options = Options(opts);
  error_.clear();
  if (!flatc_rs_parse_flexbuffer(Bytes(source), &options, SinkTo(&buffer),
                                 SinkTo(&error_))) {
    return false;
  }
  AddValue(flexbuffers::GetRoot(buffer), builder);
  builder->Finish();
  return true;
}

void Parser::Serialize() {
  std::vector<uint8_t> buffer;
  const auto options = Options(opts);
  error_.clear();
  flatc_rs_serialize(impl_.get(), &options, SinkTo(&buffer), SinkTo(&error_));
  Finish(true, buffer, 0);
}

bool Parser::Deserialize(const uint8_t* buf, size_t size) {
  error_.clear();
  const bool ok =
      flatc_rs_deserialize(impl_.get(), Bytes(buf, size), SinkTo(&error_));
  UpdateDefinitions();
  return ok;
}

std::string Parser::ConformTo(const Parser& base) {
  flatc_rs_conform_to(impl_.get(), base.impl_.get(), SinkTo(&error_));
  return error_;
}

void Parser::UpdateDefinitions() {
  structs_ = SymbolTable<StructDef>();
  enums_ = SymbolTable<EnumDef>();
  root_struct_def_ = nullptr;
  FlatcRsDefinitionVisitor visitor;
  visitor.context = this;
  visitor.enumeration = [](void* context, FlatcRsBytes name,
                           FlatcRsBytes full_name, bool is_union) {
    auto& enums = static_cast<Parser*>(context)->enums_;
    enums.Add(ToString(full_name), ToString(name))->is_union = is_union;
  };
  visitor.object = [](void* context, FlatcRsBytes name, FlatcRsBytes full_name,
                      bool is_struct) {
    auto& structs = static_cast<Parser*>(context)->structs_;
    structs.Add(ToString(full_name), ToString(name))->fixed = is_struct;
  };
  visitor.field = [](void* context, size_t object, FlatcRsField source) {
    auto& structs = static_cast<Parser*>(context)->structs_.vec;
    auto& enums = static_cast<Parser*>(context)->enums_.vec;
    const auto name = ToString(source.name);
    auto field = structs[object]->fields.Add(name, name);
    field->deprecated = source.is_deprecated;
    field->required = source.is_required;
    field->optional = source.is_optional;
    auto& type = field->value.type;
    type.base_type = static_cast<BaseType>(source.base_type);
    type.element = static_cast<BaseType>(source.element);
    type.fixed_length = source.fixed_length;
    if (source.object >= 0) type.struct_def = structs[source.object];
    if (source.enumeration >= 0) type.enum_def = enums[source.enumeration];
  };
  visitor.root = [](void* context, size_t object) {
    auto parser = static_cast<Parser*>(context);
    parser->root_struct_def_ = parser->structs_.vec[object];
  };
  flatc_rs_visit_definitions(impl_.get(), visitor);
}

bool Parser::SupportsOptionalScalars(const IDLOptions& opts) {
  return flatc_rs_support_optional_scalars(opts.lang_to_generate);
}

namespace {

const char* TableText(const Parser& parser, const void* table,
                      const std::string* name, std::string* text) {
  static thread_local std::string error;
  const auto options = Options(parser.opts);
  const auto name_bytes = name ? Bytes(*name) : FlatcRsBytes{nullptr, 0};
  std::string result;
  if (!flatc_rs_table_text(parser.impl(), static_cast<const uint8_t*>(table),
                           name ? &name_bytes : nullptr, &options,
                           SinkTo(&result), SinkTo(&error))) {
    return error.c_str();
  }
  *text += result;
  return nullptr;
}

}  // namespace

const char* GenText(const Parser& parser, const void* flatbuffer,
                    std::string* text) {
  const auto root = parser.opts.size_prefixed
                        ? GetSizePrefixedRoot<Table>(flatbuffer)
                        : GetRoot<Table>(flatbuffer);
  return TableText(parser, root, nullptr, text);
}

const char* GenTextFromTable(const Parser& parser, const void* table,
                             const std::string& tablename, std::string* text) {
  return TableText(parser, table, &tablename, text);
}

const char* GenTextFile(const Parser& parser, const std::string& path,
                        const std::string& file_name) {
  if (!parser.builder_.GetSize()) return nullptr;
  std::string text;
  const auto error =
      GenText(parser, parser.builder_.GetBufferPointer(), &text);
  if (error) return error;
  return flatc_rs::Save(parser.opts, path + file_name + ".json", text)
             ? nullptr
             : "SaveFile failed";
}

}  // namespace flatbuffers
