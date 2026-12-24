#include <cstdio>
#include <memory>

#include "convert.h"
#include "flatbuffers/code_generator.h"
#include "options.h"

using flatc_rs::Bytes;
using flatc_rs::SinkTo;

namespace flatbuffers {

namespace {

// Writes what a parser read in proto mode as a schema.
class ProtoConverter : public CodeGenerator {
 public:
  explicit ProtoConverter(bool no_log) : no_log_(no_log) {}

  Status GenerateCode(const Parser& parser, const std::string& path,
                      const std::string& filename) override {
    std::string schema;
    const Status status = GenerateCodeString(parser, filename, schema);
    if (status != Status::OK) return status;
    return flatc_rs::Save(parser.opts, path + filename + ".fbs", schema)
               ? Status::OK
               : Status::ERROR;
  }

  Status GenerateCodeString(const Parser& parser, const std::string& filename,
                            std::string& output) override {
    std::string messages;
    const auto options = flatc_rs::Options(parser.opts);
    const bool ok =
        flatc_rs_proto_schema(parser.impl(), Bytes(filename), &options,
                              SinkTo(&output), SinkTo(&messages));
    if (!no_log_ && !messages.empty()) {
      fprintf(stderr, "%s\n", messages.c_str());
    }
    status_detail = messages;
    return ok ? Status::OK : Status::ERROR;
  }

  Status GenerateCode(const uint8_t*, int64_t, const CodeGenOptions&) override {
    return Status::NOT_IMPLEMENTED;
  }

  Status GenerateMakeRule(const Parser&, const std::string&, const std::string&,
                          std::string&) override {
    return Status::NOT_IMPLEMENTED;
  }

  Status GenerateGrpcCode(const Parser&, const std::string&,
                          const std::string&) override {
    return Status::NOT_IMPLEMENTED;
  }

  Status GenerateRootFile(const Parser&, const std::string&) override {
    return Status::NOT_IMPLEMENTED;
  }

  bool IsSchemaOnly() const override { return false; }
  bool SupportsBfbsGeneration() const override { return false; }
  bool SupportsRootFileGeneration() const override { return false; }
  IDLOptions::Language Language() const override { return IDLOptions::kProto; }
  std::string LanguageName() const override { return "proto"; }

 private:
  const bool no_log_;
};

}  // namespace

// Declared in `src/idl_gen_fbs.h` of upstream.
std::unique_ptr<CodeGenerator> NewFBSCodeGenerator(bool no_log) {
  return std::unique_ptr<CodeGenerator>(new ProtoConverter(no_log));
}

}  // namespace flatbuffers
