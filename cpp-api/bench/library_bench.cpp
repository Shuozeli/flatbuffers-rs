// Speed of the library behind `flatbuffers::Parser`. It is linked with the
// official library or with the one in Rust; see `docs/cpp-api.md`.

#include <benchmark/benchmark.h>

#include <cstdio>
#include <cstdlib>
#include <string>
#include <vector>

#include "flatbuffers/idl.h"
#include "flatbuffers/reflection.h"

namespace {

void Check(bool ok, const std::string& message) {
  if (ok) return;
  fprintf(stderr, "failed: %s\n", message.c_str());
  exit(1);
}

// A schema with `count` tables that refer to each other.
std::string LargeSchema(int count) {
  std::string schema = "namespace bench;\nenum Color:byte { Red, Green }\n";
  for (int i = 0; i < count; i++) {
    const auto id = std::to_string(i);
    const auto other = std::to_string(i / 2);
    schema += "struct S" + id + " { x:float; y:float; z:int; }\n";
    schema += "table T" + id +
              " { id:ulong; name:string (required); color:Color = Green; "
              "position:S" + other + "; values:[int]; next:T" + other +
              "; children:[T" + other + "]; ratio:double = 1.5; }\n";
  }
  return schema + "root_type T" + std::to_string(count - 1) + ";\n";
}

const char kMonsters[] =
    "struct Vec3 { x:float; y:float; z:float; }\n"
    "table Monster { name:string; hp:short = 100; pos:Vec3; "
    "inventory:[ubyte]; tags:[string]; rate:double; }\n"
    "table Monsters { list:[Monster]; }\nroot_type Monsters;\n";

std::string LargeJson(int count) {
  std::string json = "{ \"list\": [\n";
  for (int i = 0; i < count; i++) {
    const auto id = std::to_string(i);
    if (i) json += ",\n";
    json += "{ \"name\": \"Monster " + id + "\", \"hp\": " +
            std::to_string(i % 1000) + ", \"pos\": { \"x\": " + id +
            ".5, \"y\": 2.25, \"z\": -3.0 }, \"inventory\": [0, 1, 2, 3, 4, 5, "
            "6, 7], \"tags\": [\"fast\", \"red\"], \"rate\": 0." + id + " }";
  }
  return json + "\n] }\n";
}

flatbuffers::IDLOptions StrictJson() {
  flatbuffers::IDLOptions options;
  options.strict_json = true;
  return options;
}

struct Parsed {
  Parsed(const std::string& schema, const std::string& json)
      : parser(StrictJson()) {
    Check(parser.Parse(schema.c_str()), parser.error_);
    if (!json.empty()) Check(parser.ParseJson(json.c_str()), parser.error_);
  }
  flatbuffers::Parser parser;
};

void ParseSchema(benchmark::State& state, const std::string& schema) {
  for (auto _ : state) {
    flatbuffers::Parser parser;
    Check(parser.Parse(schema.c_str()), parser.error_);
    benchmark::DoNotOptimize(parser);
  }
  state.SetBytesProcessed(state.iterations() * schema.size());
}

void SerializeSchema(benchmark::State& state, const std::string& schema) {
  Parsed parsed(schema, "");
  for (auto _ : state) {
    parsed.parser.Serialize();
    benchmark::DoNotOptimize(parsed.parser.builder_.GetBufferPointer());
  }
  state.SetBytesProcessed(state.iterations() *
                          parsed.parser.builder_.GetSize());
}

void DeserializeSchema(benchmark::State& state, const std::string& schema) {
  Parsed parsed(schema, "");
  parsed.parser.Serialize();
  const auto& builder = parsed.parser.builder_;
  for (auto _ : state) {
    flatbuffers::Parser parser;
    Check(parser.Deserialize(builder.GetBufferPointer(), builder.GetSize()),
          "Deserialize");
    benchmark::DoNotOptimize(parser);
  }
  state.SetBytesProcessed(state.iterations() * builder.GetSize());
}

void ParseJson(benchmark::State& state, const std::string& schema,
               const std::string& json) {
  Parsed parsed(schema, "");
  for (auto _ : state) {
    Check(parsed.parser.ParseJson(json.c_str()), parsed.parser.error_);
    benchmark::DoNotOptimize(parsed.parser.builder_.GetBufferPointer());
  }
  state.SetBytesProcessed(state.iterations() * json.size());
}

void WriteJson(benchmark::State& state, const std::string& schema,
               const std::string& json) {
  Parsed parsed(schema, json);
  const auto buffer = parsed.parser.builder_.GetBufferPointer();
  size_t size = 0;
  for (auto _ : state) {
    std::string text;
    Check(!flatbuffers::GenText(parsed.parser, buffer, &text), "GenText");
    size = text.size();
    benchmark::DoNotOptimize(text);
  }
  state.SetBytesProcessed(state.iterations() * size);
}

void ParseFlexBuffer(benchmark::State& state, const std::string& json) {
  flatbuffers::Parser parser;
  for (auto _ : state) {
    flexbuffers::Builder builder;
    Check(parser.ParseFlexBuffer(json.c_str(), nullptr, &builder),
          parser.error_);
    benchmark::DoNotOptimize(builder.GetBuffer().data());
  }
  state.SetBytesProcessed(state.iterations() * json.size());
}

// The functions of `reflection.h`, which need a binary schema.
struct Reflected : Parsed {
  Reflected(const std::string& schema, const std::string& json)
      : Parsed(schema, json) {
    const auto& builder = parser.builder_;
    data.assign(builder.GetBufferPointer(),
                builder.GetBufferPointer() + builder.GetSize());
    parser.Serialize();
    binary_schema.assign(builder.GetBufferPointer(),
                         builder.GetBufferPointer() + builder.GetSize());
    this->schema = reflection::GetSchema(binary_schema.data());
  }
  std::vector<uint8_t> data;
  std::vector<uint8_t> binary_schema;
  const reflection::Schema* schema;
};

void VerifyByReflection(benchmark::State& state, const std::string& schema,
                        const std::string& json) {
  Reflected reflected(schema, json);
  for (auto _ : state) {
    Check(flatbuffers::Verify(*reflected.schema,
                              *reflected.schema->root_table(),
                              reflected.data.data(), reflected.data.size()),
          "Verify");
  }
  state.SetBytesProcessed(state.iterations() * reflected.data.size());
}

void CopyByReflection(benchmark::State& state, const std::string& schema,
                      const std::string& json) {
  Reflected reflected(schema, json);
  const auto root = flatbuffers::GetAnyRoot(reflected.data.data());
  for (auto _ : state) {
    flatbuffers::FlatBufferBuilder builder;
    builder.Finish(flatbuffers::CopyTable(
        builder, *reflected.schema, *reflected.schema->root_table(), *root));
    benchmark::DoNotOptimize(builder.GetBufferPointer());
  }
  state.SetBytesProcessed(state.iterations() * reflected.data.size());
}

}  // namespace

int main(int argc, char** argv) {
  using benchmark::RegisterBenchmark;
  const auto small_schema = std::string(kMonsters);
  const auto large_schema = LargeSchema(1000);
  const auto small_json = LargeJson(1);
  const auto large_json = LargeJson(10000);

  RegisterBenchmark("ParseSchema/small", ParseSchema, small_schema);
  RegisterBenchmark("ParseSchema/2000_types", ParseSchema, large_schema);
  RegisterBenchmark("SerializeSchema/small", SerializeSchema, small_schema);
  RegisterBenchmark("SerializeSchema/2000_types", SerializeSchema,
                    large_schema);
  RegisterBenchmark("DeserializeSchema/small", DeserializeSchema, small_schema);
  RegisterBenchmark("DeserializeSchema/2000_types", DeserializeSchema,
                    large_schema);
  RegisterBenchmark("ParseJson/small", ParseJson, small_schema, small_json);
  RegisterBenchmark("ParseJson/10000_tables", ParseJson, small_schema,
                    large_json);
  RegisterBenchmark("WriteJson/small", WriteJson, small_schema, small_json);
  RegisterBenchmark("WriteJson/10000_tables", WriteJson, small_schema,
                    large_json);
  RegisterBenchmark("ParseFlexBuffer/small", ParseFlexBuffer, small_json);
  RegisterBenchmark("ParseFlexBuffer/10000_tables", ParseFlexBuffer,
                    large_json);
  RegisterBenchmark("Verify/small", VerifyByReflection, small_schema,
                    small_json);
  RegisterBenchmark("Verify/10000_tables", VerifyByReflection, small_schema,
                    large_json);
  RegisterBenchmark("CopyTable/small", CopyByReflection, small_schema,
                    small_json);
  RegisterBenchmark("CopyTable/10000_tables", CopyByReflection, small_schema,
                    large_json);
  benchmark::Initialize(&argc, argv);
  benchmark::RunSpecifiedBenchmarks();
}
